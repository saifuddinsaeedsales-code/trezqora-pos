# F9: Day close (PLAN ONLY, nothing is built)

Status: **plan for the Owner's decision (11 Dec 2026; citations re-checked for Batch B item 11, EA-02, 29 Dec 2026).**
No F9 code, table, migration or screen exists in this repo. The full design for EA-02 is in `audit/LAST_RUN.md`.
Nothing below is built until the Owner approves it. Source item: `docs/PRINCIPLES_GAP_REPORT.md` section (c), F9
("an Owner 'close day' that records the day's totals as a chained row, and refuses postings dated into a closed day").

## Mukhtasar (simple Roman Urdu summary)

1. Din ke aakhir mein Owner apna PIN de kar "Day Close" karega; us din ki sales, returns, cash, tax aur vouchers ke
   totals ek mehfooz (chained) record mein save ho jayenge jo baad mein badla nahi ja sakta.
2. Band din (closed day) ki tareekh par koi naya bill, return, GRN ya voucher post nahi hoga; system saaf message dega.
3. Agar kisi counter ki shift abhi khuli hai, ya kisi counter ka data abhi sync nahi hua, to Day Close nahi hoga.
4. Ghalat Day Close ko mitaya nahi jayega; Owner PIN se ek "Reopen" record banega (wajah ke saath), phir dobara close.
5. Internet ki zaroorat nahi; har kaam offline chalega, aur bill/print kabhi Day Close ki wajah se nahi rukega
   (sirf purani band tareekh par posting rukegi).

## What the code does today (read before planning)

- A shift is the only close: `shift::open` (`src-tauri/core/src/shift.rs:63`), `shift::close` (`shift.rs:280`) with blind
  counting and `shift::expected_for` (`shift.rs:182`). There is no day-level record.
- Every posting goes through `db::posting` (`src-tauri/core/src/db.rs:118`): one savepoint that runs the shared guard
  (licence + monotonic clock, `guard.rs:15`, called from `guard::on_posting`, `guard.rs:49`) and raises `highest_tx_timestamp`. This is the single place a "closed day"
  check would go, so no posting path can skip it (the `b1_no_posting_path_bypasses_the_guard` test already enforces
  that every posting uses this path).
- The shop day is the shop-local date of a UTC timestamp: `expiry::local_date` (`src-tauri/core/src/expiry.rs:96`),
  using the shop timezone in `app_settings.timezone`. Reports cut days the same way (`reports::sales_report`,
  `src-tauri/core/src/reports.rs:263`).
- Owner writes that belong to the whole shop need the primary counter (`perms::owner_write`, `perms.rs:49`, and the
  `counters.is_primary` row, `app.rs:272`). LAN sync (`sync::sync_round`, `sync.rs:1088`) moves rows between counters.
- Vouchers with no shift are already totalled per shop day by A5 (`reports::vouchers_outside_closing`).

## Proposed design (for approval)

1. **New chained table `day_closes`** (additive migration, rollback in its header): shop date, counter that closed it,
   Owner id, totals per shop day (sales, returns, net cash, card/other, tax, Customer Credit given and received,
   vouchers in and outside shift closings, shift count, variance sum), `items_digest` of the shift ids covered,
   `created_at` from Rust, normal hash-chain fields. A `day_reopens` chained table records a reopen (date, reason,
   Owner id). Both get BEFORE UPDATE/DELETE immutability triggers like F8.
2. **Close (Owner + Owner PIN, primary counter only, audit-logged):** refused when any shift that touches that shop
   date is still OPEN on any counter, when a paired counter has not synced since the date ended, when the date is today
   or in the future, or when the previous day is not closed (no gaps), unless the Owner ticks "close earlier days too".
   Totals are computed by the same report functions the Owner already sees, so the record matches TF04.
3. **Refusal of back-dated postings:** inside `db::posting`, a posting whose shop-local date (`now` in the shop
   timezone) is a closed, not reopened, date is refused with "This day is closed by the Owner". With a correct clock
   `now` is always today, so normal selling never hits this; it only stops a PC whose clock is set back into a closed
   day (this adds to the M2 clock-rollback checks, it does not replace them).
4. **Reports** show "Closed by the Owner at <time>" on a closed day, and a warning if today's live totals for that date
   no longer equal the stored totals (that can only happen through a sync row that arrived late; see risks).

## Offline cases

- Every step is local; no network call. A counter that is offline keeps selling today. It cannot post into a closed
  past day even offline, because the closed-day list is in its own database once synced (and a counter that never
  received the close is blocked from making the close stale by rule 2: the primary refuses to close until that counter
  has synced past the date).
- If a counter is switched off for days, the Owner sees "Counter C2 has not synced since <date>" and can either wait,
  or (Owner PIN, audit-logged, reason required) mark that counter as "not used that day". Rows from that counter that
  later arrive dated into the closed day are not lost: they are quarantined (existing `sync` quarantine) and listed
  for the Owner, who decides to reopen the day or record a correction.

## Multi-counter cases

- Only the primary counter closes a day (one source of truth, like the timezone and other shop-wide settings).
- All counters' shifts that touch the date must be CLOSED first; the close lists each counter and shift it covered.
- The `day_closes` row is synced to the other counters, so each counter refuses back-dated posting too.
- A shift that runs past midnight (opened 22:00, closed 02:00 next day) holds bills of two shop days. Each bill
  counts on its own shop date (as the reports already do); the proposal is that the shift itself is listed on the day
  it is closed, and the earlier day can be closed only after that shift is closed. The Owner should confirm this
  rule (it is a choice, see "Decisions needed").

## How a wrong close is corrected

- Nothing is ever edited or deleted (chained, immutable records, same as every other posted record).
- The Owner uses "Reopen day" (Owner PIN, reason of at least 10 characters, audit-logged), which writes a
  `day_reopens` row. The day then accepts corrections (for example a return or a voucher dated by the counter's clock
  is still today, so in practice the correction is posted today and the reopen is only needed when the totals record
  itself is wrong).
- The Owner then closes the day again; the new `day_closes` row is the one that counts and the report shows both,
  with "Reopened by the Owner: <reason>" between them. Each close and reopen is visible to an auditor.

## Risks

1. A shop that forgets to close days gets no harm (selling never stops), but the control then gives no protection;
   a reminder banner for the Owner is proposed, not a block.
2. Late LAN sync is the main risk: a counter that was offline can bring rows dated into a closed day. The plan stops
   the close until every paired counter has synced past the date, and quarantines anything that still arrives late.
3. Changing the shop timezone changes where days are cut. The plan refuses a timezone change while the last 7 days
   are not closed under the same zone, or asks the Owner to reopen them (needs the Owner's choice).
4. The extra check in `db::posting` runs on every posting; it is one indexed lookup by date, but it touches the most
   important path in the app, so it needs its own tests on every posting kind and the full regression suite.
5. `pkr_golden.txt` must stay byte-identical: the golden flow never closes a day, so reports would show nothing new
   for it; this must be proven by the golden test before merge.

## Decisions needed from the Owner

1. Approve or change the design above (table, Owner PIN, primary counter only).
2. A shift that crosses midnight: count it on the day it is closed (proposed) or the day it opened?
3. Should "close day" be required (block tomorrow's first sale until yesterday is closed), or optional with a
   reminder (proposed: optional, because selling must never be blocked)?
4. May the Owner mark an unsynced counter as "not used that day", or must the close always wait for it?
