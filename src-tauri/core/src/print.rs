//! Receipt printing (Blueprint 1.8, 2): ESC/POS bytes go RAW to the Windows print spooler (`OpenPrinterW` ->
//! `StartDocPrinterW` with datatype `RAW` -> `WritePrinter` -> `EndDocPrinter`), never through an OS print dialog or
//! a replaced driver. `NETWORK` printers take the same bytes on TCP port 9100. Printing runs after the sale has
//! committed and never blocks or undoes it; a failure is reported so the cashier can reprint.
use crate::{CoreError, Result};
use std::io::Write;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// The spooler calls the print path makes, in order. A test double records them; Windows uses the real API.
pub trait RawPrinter {
    fn open(&mut self, printer: &str) -> Result<()>;
    fn start_doc(&mut self, doc_name: &str, datatype: &str) -> Result<()>;
    /// Returns how many bytes were accepted.
    fn write(&mut self, bytes: &[u8]) -> Result<usize>;
    fn end_doc(&mut self) -> Result<()>;
    fn close(&mut self);
}

/// Sends one RAW job. The printer is always closed, also after an error.
pub fn print_raw(p: &mut dyn RawPrinter, printer: &str, doc_name: &str, bytes: &[u8]) -> Result<()> {
    p.open(printer)?;
    let res = (|| {
        p.start_doc(doc_name, "RAW")?;
        let mut sent = 0;
        while sent < bytes.len() {
            let n = p.write(&bytes[sent..])?;
            if n == 0 {
                return Err(CoreError::Invalid("printer accepted no data".into()));
            }
            sent += n;
        }
        p.end_doc()
    })();
    p.close();
    res
}

/// Raw TCP (port 9100) for network printers; 3 s timeouts so a dead printer never hangs the counter.
pub fn print_tcp(address: &str, bytes: &[u8]) -> Result<()> {
    let target = if address.contains(':') {
        address.to_string()
    } else {
        format!("{address}:9100")
    };
    let addr = target
        .to_socket_addrs()
        .map_err(|e| CoreError::Invalid(format!("printer address {target}: {e}")))?
        .next()
        .ok_or_else(|| CoreError::Invalid(format!("printer address {target} not found")))?;
    let mut s =
        TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| CoreError::Invalid(format!("printer offline: {e}")))?;
    s.set_write_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| CoreError::Invalid(format!("printer: {e}")))?;
    s.write_all(bytes).map_err(|e| CoreError::Invalid(format!("printer: {e}")))?;
    Ok(())
}

/// Printer settings from `app_settings`.
pub struct PrinterSetup {
    pub name: String,
    pub connection: String,
    pub address: String,
}

pub fn setup(conn: &rusqlite::Connection) -> Result<PrinterSetup> {
    Ok(conn.query_row(
        "SELECT printer_name, printer_connection, printer_address FROM app_settings WHERE id = 1",
        [],
        |r| {
            Ok(PrinterSetup {
                name: r.get(0)?,
                connection: r.get(1)?,
                address: r.get(2)?,
            })
        },
    )?)
}

/// Prints with the configured printer: `NETWORK` over TCP, everything else RAW through the spooler.
pub fn submit(setup: &PrinterSetup, doc_name: &str, bytes: &[u8]) -> Result<()> {
    if setup.connection == "NETWORK" {
        return print_tcp(&setup.address, bytes);
    }
    #[cfg(windows)]
    {
        let mut p = spooler::WinSpooler::default();
        let name = if setup.name.trim().is_empty() {
            spooler::default_printer()?
        } else {
            setup.name.clone()
        };
        print_raw(&mut p, &name, doc_name, bytes)
    }
    #[cfg(not(windows))]
    {
        let _ = (doc_name, bytes);
        Err(CoreError::Invalid("the Windows print spooler is only available on Windows".into()))
    }
}

/// Windows spooler through the `printers` crate (safe API; the Win32 FFI lives in that crate, so this crate keeps
/// `#![forbid(unsafe_code)]`). The crate sends one whole job per call (`OpenPrinterW`, `StartDocPrinterW` with
/// datatype `RAW`, `WritePrinter`, `EndDocPrinter`), so `write` collects the bytes and `end_doc` submits them.
#[cfg(windows)]
pub mod spooler {
    use super::RawPrinter;
    use crate::{CoreError, Result};
    use printers::common::base::job::PrinterJobOptions;
    use printers::common::base::printer::Printer;
    use printers::common::converters::Converter;

    #[derive(Default)]
    pub struct WinSpooler {
        printer: Option<Printer>,
        doc_name: String,
        datatype: String,
        buf: Vec<u8>,
    }

    pub fn default_printer() -> Result<String> {
        printers::get_default_printer()
            .map(|p| p.system_name)
            .ok_or_else(|| CoreError::Invalid("no printer name set and no default printer".into()))
    }

    impl RawPrinter for WinSpooler {
        fn open(&mut self, printer: &str) -> Result<()> {
            let p = printers::get_printer_by_name(printer).ok_or_else(|| CoreError::Invalid(format!("printer {printer} not found")))?;
            self.printer = Some(p);
            self.buf.clear();
            Ok(())
        }
        fn start_doc(&mut self, doc_name: &str, datatype: &str) -> Result<()> {
            if self.printer.is_none() {
                return Err(CoreError::Invalid("printer is not open".into()));
            }
            self.doc_name = doc_name.to_string();
            self.datatype = datatype.to_string();
            Ok(())
        }
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            self.buf.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn end_doc(&mut self) -> Result<()> {
            let p = self
                .printer
                .as_ref()
                .ok_or_else(|| CoreError::Invalid("printer is not open".into()))?;
            let props = [("document-format", self.datatype.as_str())];
            let options = PrinterJobOptions {
                name: Some(self.doc_name.as_str()),
                raw_properties: &props,
                converter: Converter::None,
            };
            // A job id of 0 is reported as an error by the crate; the cashier can reprint.
            p.print(&self.buf, options)
                .map(|_job_id| ())
                .map_err(|e| CoreError::Invalid(format!("printer: {}", e.message)))
        }
        fn close(&mut self) {
            self.printer = None;
            self.buf.clear();
        }
    }
}
