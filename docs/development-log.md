# Development log

## 2026-12-07: Starting the stock app

**Why a separate app.** The POS has an inventory screen, but adding stock there only adds; it doesn't fit how the owner works, which is by hand: counting the shelf, writing down what was bought and for how much, and checking what each drink really costs. The owner also shared a food-costing video and wants the same method: cost per serving from the recipe, a margin target, and the price that reaches it. Rice meals, pizza and new flavored drinks are coming, so new items need a cost and a price before they go on the POS.

**Where it runs.** The owner wants it on a MacBook, an iPhone, the shop's Android tablet and a Windows laptop. There's no App Store account, so I made one web app that installs from the browser on all four. It keeps working offline: entries are saved on the device and sent in order later.

**Why Rust.** I wrote it in Rust with Dioxus 0.7, compiled to WebAssembly. The costing math is its own crate (`crates/costing`) with unit tests, so the numbers can be checked without the screens.

**Hosting.** Putting it on the POS's Vercel account would work, since it's only static files, but Vercel's Hobby plan is for non-commercial personal use, and this is paid work for a business. Cloudflare Pages' free plan has no such limit, so I host it there as `brew-ni-cat-inventory`.

**Database.** It uses the shop's existing Supabase project, so it can read the POS menu and sales directly, under the same staff check the POS uses. Its own tables start with `inv_`. I dry-ran the migration on an in-memory Postgres (PGlite) with stand-ins for Supabase's roles and staff check:

- Staff can add and void entries but not edit or delete them.
- Recipes save with their lines in one step.
- Two devices can't save two recipes for the same size and flavor.
- A non-staff account sees nothing and a guest is refused.
- The undo removes everything.

It is not applied to the live database yet; that waits for an OK.

**What I need from the owner.**

1. Receipts or prices and pack sizes for the ingredients.
2. How many grams or mL of each ingredient go into each item and size.
3. The new menu items.
4. Whether the shop is VAT-registered.
5. Monthly rent, wages and bills.
6. The reopening date.

## 2026-12-07: One stock list for POS, Stock and Connect

The database plan in the first entry is superseded for the shared app. The original tables were applied and are retained; the shared app reads POS amounts and recipe mappings instead of using a parallel shelf balance. Recipe amounts follow the POS's base, size, flavor, combined and add-on rules. Stock reads fulfilled Connect orders through the existing POS sales rows rather than counting them again.

Two Android installations can upload the same absolute quantity for different reasons. A timed merge cannot tell a real adjustment from another device's newly downloaded value. I replaced it with explicit, idempotent operations: Android keeps them in Room while offline, and Supabase applies each ID once under a row lock. Staff counts use the existing amount as a precondition. Legacy menu and recipe uploads cannot overwrite explicitly managed availability or targets.

The shared migrations were staged in production with approval. I verified the three guards, staff-only RPC grants and the new Realtime publication entries. The production quantity-write gate is **off**. No shop stock or menu rows were edited for testing. The [cutover checklist](shared-stock-cutover.md) covers release approval, the two devices and verification before activation.

**Release update.** POS build 10154 was published to the shop's auto-update feed after verifying the APK signature and checksum. I armed the production quantity-write switch for the two known tills. The first report matched; the main till still needs to check in. The database will enable writes once both report matching quantities and no queued changes. No second release or manual switch is needed for a clean cutover.

## 2026-12-08: Sales load again on Money and Recipes

Since the shared-stock commit, the Money page's monthly report and the Recipes page's list of recently sold items without recipes couldn't load sales. When I reformatted the sales query, I lost the `\` line continuation inside the Rust string, which left nine spaces in the URL's `select=` list. Supabase refuses that with a 400 ("failed to parse select parameter"). I restored the continuation. A read-only request to the live database refuses the old query and accepts the new one.
