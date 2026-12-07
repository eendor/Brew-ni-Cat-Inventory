# Shared stock cutover

Stock, Android POS, POS web and Connect all use the same Supabase project. Deploying the shared schema and enabling quantity writes are **different steps**.

## Stage and verify

1. Apply `20261207130000_shared_stock_operations.sql` and `20261207140000_link_stock_app_to_pos.sql` in order, with approval. This stages the RPCs and subscriptions without changing stock quantities. Confirm `select enabled from private.inv_stock_cutover;` is false.
2. Deploy the Stock app and check that it shows the same ingredients and amounts as the POS, along with staff recipe and menu tools. Confirm unsigned requests cannot access staff quantities, receipts or recipes.
3. Test using fixtures, not shop transactions: a normal sale, two devices deducting the same ingredient, a repeated request, a sale arriving during a count, a recipe target edit and a sold-out change. The same operation ID must not deduct twice. Confirm completed Connect orders count once in Money.
4. Before publishing any Android APK, get separate release approval. Prepare a backup of each POS's Room data, confirm pending local sales and catalog edits have reached Supabase, and coordinate a short no-sales window. Existing absolute snapshots have no trustworthy per-device history to merge; do not replay old sales as new deductions.

## Enable after the Android update

1. Upgrade **both the counter tablet and the other POS device**, and any other terminal that uploads inventory. Verify the installed builds and staff connections. The updated app has a durable stock operation queue and does not bulk-upload inventory or recipes. A server-side guard stops old bulk snapshots after activation, but it cannot turn sales from an old app into new operations.
2. Verify pending operation queues and the POS's displayed quantities. Build 10154 reports a hashed device ID, build, number of queued edits, and count of quantity differences after a successful shared-data download. Read `private.inv_pos_stock_ready` for recent reports without printing device hashes. A report isn't approval to enable writes: identify the active terminals and review any differences. An updated terminal keeps existing local quantities intact while the write gate is closed. Reconcile any differences with a physical count before resuming sales. The production rollout is armed for the two known tills. It enables writes once both have reported the release build, no queued operations and matching quantities. A different device cannot substitute for a required till. If a report shows a discrepancy, reconcile before opening writes. For a future manual cutover, enable the gate only when all terminals are ready:
   ```sql
   update private.inv_stock_cutover set enabled = true where singleton;
   ```
3. Refresh Stock and sync both terminals. Confirm receipts and updates everywhere using an approved stocktake or actual shop workflow. Don't create a test sale or change a real menu item just for verification without staff agreement.

If a count is rejected, review the current stock and do a fresh count; do not resend it with a new ID unchanged. Android shows refused operations on the inventory screen; Stock shows refused operations under History. Pending operations survive retries or temporary gate closure.

## Pause or recover

After a cutover, **don't set the staging flag back to false while any legacy clients can upload**: that flag is also what turns on the legacy snapshot guard. If a temporary pause is needed, stop POS inventory work and take the site out of staff use first; coordinate a separate database change to pause the operation RPC without letting legacy uploads back in. An old APK is not a safe rollback for a Room schema bump.

The SQL rollback files are for an unused staging environment only. They refuse to discard live ledgers or shared metadata. They do not undo prior quantities or recipe edits.

## Local checks

```sh
cargo test -p costing --locked
cargo check -p stock-app --target wasm32-unknown-unknown --locked
# With @electric-sql/pglite 0.5.8 installed in this project or PGLITE_MODULE pointing to its entrypoint:
node scripts/test_shared_stock.mjs
# Build from app/ using SUPABASE_URL=https://stock-test.invalid and a dummy publishable key.
# Then use Playwright with Chromium installed, or set PLAYWRIGHT_MODULE to its entrypoint:
node scripts/test_shared_browser.mjs
# In the POS repo:
bash ./gradlew --offline :app:testDebugUnitTest
```
