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

#[cfg(windows)]
pub mod spooler {
    use super::RawPrinter;
    use crate::{CoreError, Result};
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Graphics::Printing::{
        ClosePrinter, EndDocPrinter, EndPagePrinter, GetDefaultPrinterW, OpenPrinterW, StartDocPrinterW, StartPagePrinter, WritePrinter,
        DOC_INFO_1W, PRINTER_HANDLE,
    };

    fn err(what: &str) -> CoreError {
        CoreError::Invalid(format!("printer: {what} failed ({})", std::io::Error::last_os_error()))
    }

    #[derive(Default)]
    pub struct WinSpooler {
        handle: Option<PRINTER_HANDLE>,
        in_page: bool,
    }

    pub fn default_printer() -> Result<String> {
        let mut len: u32 = 0;
        // First call reports the buffer size.
        let _ = unsafe { GetDefaultPrinterW(None, &mut len) };
        if len == 0 {
            return Err(CoreError::Invalid("no printer name set and no default printer".into()));
        }
        let mut buf = vec![0u16; len as usize];
        if !unsafe { GetDefaultPrinterW(Some(PWSTR(buf.as_mut_ptr())), &mut len) }.as_bool() {
            return Err(err("GetDefaultPrinter"));
        }
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Ok(String::from_utf16_lossy(&buf[..end]))
    }

    impl RawPrinter for WinSpooler {
        fn open(&mut self, printer: &str) -> Result<()> {
            let name = HSTRING::from(printer);
            let mut h = PRINTER_HANDLE::default();
            unsafe { OpenPrinterW(PCWSTR(name.as_ptr()), &mut h, None) }
                .map_err(|e| CoreError::Invalid(format!("printer {printer}: {e}")))?;
            self.handle = Some(h);
            Ok(())
        }
        fn start_doc(&mut self, doc_name: &str, datatype: &str) -> Result<()> {
            let h = self.handle.ok_or_else(|| err("open"))?;
            let doc = HSTRING::from(doc_name);
            let dt = HSTRING::from(datatype);
            let info = DOC_INFO_1W {
                pDocName: PWSTR(doc.as_ptr() as *mut u16),
                pOutputFile: PWSTR::null(),
                pDatatype: PWSTR(dt.as_ptr() as *mut u16),
            };
            if unsafe { StartDocPrinterW(h, 1, &info) } == 0 {
                return Err(err("StartDocPrinter"));
            }
            if !unsafe { StartPagePrinter(h) }.as_bool() {
                let _ = unsafe { EndDocPrinter(h) };
                return Err(err("StartPagePrinter"));
            }
            self.in_page = true;
            Ok(())
        }
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            let h = self.handle.ok_or_else(|| err("open"))?;
            let mut written: u32 = 0;
            let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
            if !unsafe { WritePrinter(h, bytes.as_ptr().cast(), len, &mut written) }.as_bool() {
                return Err(err("WritePrinter"));
            }
            Ok(written as usize)
        }
        fn end_doc(&mut self) -> Result<()> {
            let h = self.handle.ok_or_else(|| err("open"))?;
            if self.in_page {
                self.in_page = false;
                let _ = unsafe { EndPagePrinter(h) };
            }
            if !unsafe { EndDocPrinter(h) }.as_bool() {
                return Err(err("EndDocPrinter"));
            }
            Ok(())
        }
        fn close(&mut self) {
            if let Some(h) = self.handle.take() {
                let _ = unsafe { ClosePrinter(h) };
            }
        }
    }
}
