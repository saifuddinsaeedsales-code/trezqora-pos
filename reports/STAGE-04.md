# STAGE 04: UI polish, POS first

## Done
- TS01 (POS): Capsule layout kept from UI Rounds 3-4. Columns "#, Item, Verify pack x/y, Unit, Price, Dose, Days, Qty EA, Amount" (CP-13); unit price is integer half-up (CP-16); "Exact" fills cash from `formatPaisa`, no float (CP-15); quick-cash 500/1,000/5,000 removed (CP-12); COLD CHAIN / CONTROLLED / SALT ADVISORY as labelled `AlertBar`s; navy total card (Subtotal, discount, tax, rounding, GRAND TOTAL · PKR, cash leg, cash given, Change or red SHORT); `FKeyBar` with the locked key map. Batch, expiry and cost stay hidden from the Cashier.
- Change moment (CP-14): after Post & print a navy overlay shows the change in large mint figures (fade 0.18 s, pop 0.32 s, off under reduced motion). It never takes focus; the next key, scan, or click closes it and the input lands in the new bill (close deferred with `setTimeout(onClose, 0)`); auto-close after 8 s.
- Held bills, Customer picker (Customer Credit wording, Owner-only limit field), Sale return (CREDIT invoice offers only CREDIT_ADJUST, CP-06) restyled with `ListState`, `PinBox`, navy RETURN TOTAL card.
- Themed `Confirm` replaces `window.confirm` in TV03, TV04 and Omni `/clear` (CP-22). Error bars have `role="alert"` (CP-19).

## Evidence
- `src/lib/changeMoment.build.test.ts` (4 tests): no input lost, animation < 0.5 s, reduced motion, no focus steal. PASS.
- Live check in headless Chrome (`tsflow.py`): overlay shown after Ctrl+S, focus stays on the scan box, a scan typed while the overlay is open closes it and adds the item to the new bill. PASS at 1366×768 and 1280×720.
- After-screenshots: `reports/screenshots/after/` (118 PNGs): every T-Code as Owner (42 ok) and as `pos_sale` Cashier (TS01-TS04, TD02, TD06, TD07, TF01, TF03 ok; the rest "not available", as nav rules say), at 1366×768 and 1920×1080. Console errors/warnings: none.
- Responsiveness: all 42 T-Codes at 1280×720 and 1600×900, horizontal-scroll check on page and `main`: no HSCROLL. Samples in `reports/screenshots/responsive/`.
- TM01 RowHead (CP-24): no React DOM nesting warning in any run.

## Not verified
- Post-and-print time on real hardware and a real thermal printer (preview has no printer; measured in Stage 8 only for the Rust posting path).
- WebView2 on Windows.

**Checkpoint:** `stage-4-done`.
