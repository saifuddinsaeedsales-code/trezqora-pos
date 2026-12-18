# Off-site backup with a synced folder (Owner note)

TREZQORA does not upload backups itself: there is no cloud service to pay for and no internet connection in the app.
The off-site copy is made by a cloud app you already use on the shop PC (OneDrive or Google Drive for desktop). The
app writes each backup into a folder; the cloud app copies that folder to the internet.

## Set it up once
1. Install OneDrive (built into Windows) or Google Drive for desktop and sign in with the shop's account.
2. Make a folder inside it, for example `C:\Users\<you>\OneDrive\TrezqoraBackups`.
3. In TV09 Settings, Backup folders, put that folder in "Synced folder" and save with the Owner PIN.
4. Press "Test backup folders" (it writes and removes a small test file), then "Back up now".
5. Open the cloud app's website on your phone and check that a `trezqora_....trezbackup` file is there.

## What the app does
- A backup is written to the synced folder at every shift close, about every 2 hours when something was sold, and at
  least once a day while the app is open. Old copies are thinned out (30 daily, 12 monthly, all of the last 48 hours).
- Each copy is first written as a `.tmp` file and renamed only when complete and checked, so the cloud app never
  uploads a half-written backup. If a copy fails, its `.tmp` file is removed at once; one left by a power cut is
  removed by a later backup once it is more than an hour old.
- The banner and Settings say "Synced folder ...: last good copy ... ago" when that folder has had no good copy for
  more than 26 hours, "the last copy failed (...)" when writing to it fails, or "no good copy yet" after you change the
  folder. The local copy still works in all these cases.

## If you see the Synced folder warning
- Check that the folder still exists and that the cloud app is signed in and not paused or full.
- Press "Back up now". The warning goes away after the next good copy.

## Restore on a new PC
Download the newest `.trezbackup` file from the cloud website, install TREZQORA, and use TV04 Encrypted Backup &
Restore with the file and the Owner recovery code. Keep the printed recovery code away from the shop (not in the
synced folder): without it no backup can be opened. Try a restore on a spare PC once in a while.
