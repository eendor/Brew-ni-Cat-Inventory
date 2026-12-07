# Brew ni Cat Stock

Stock counts, recipes and costing for the shop. I built it for the owner as its own app and repository. It shares one Supabase database with the POS and Connect: there isn't a second copy of the pantry, recipes, or menu.

It is a web app written in Rust with Dioxus, so one build runs on the owner's MacBook, iPhone, the shop's Android tablet and a Windows laptop. Nothing goes through an app store.

Live: <https://brew-ni-cat-inventory.pages.dev>

## Putting it on each device

Open the address once while online and sign in. After that it opens without internet too.

- **iPhone or iPad:** Safari, Share, Add to Home Screen.
- **Android tablet:** Chrome, the menu, Install app (or Add to Home screen).
- **MacBook:** Safari, File, Add to Dock. In Chrome, the install button in the address bar.
- **Windows laptop:** Edge or Chrome, the install button in the address bar.

## Signing in

Use a staff account: a Supabase Auth account with `app_metadata.role` set to `staff`, the same check the POS uses. The POS tablet's account works. Any other account is turned away at sign-in, and the database shows it nothing anyway.

## What it does

- **Stock:** the POS amount on hand, shown in packs and loose units. The POS deducts sales; this app never subtracts them a second time. Pack size, fallback price and stock-list organization are extra details kept here.
- **Purchases, counts, use and spoilage:** once shared quantity writes are enabled, each entry changes the same POS ingredient and leaves a receipt in History. Undo is recorded; it won't change a later physical count.
- **Count:** draft a stocktake even offline. Shared counts are checked against the amount when the draft started. If another device changed it, verify the shelf again rather than overwriting the new amount.
- **Recipes & menu:** edit the POS's base, size, flavor, combination or add-on mappings, or mark an item sold out or available. A combo uses the recipes of the foods and drinks it contains. Add new menu products in the POS editor; they'll appear here after sync.
- **Money:** the month's POS sales, including completed Connect orders, serving costs, fixed costs, profit estimates, break-even and payback. Ingredient costs use today's recipes and prices, so figures aren't historical accounting totals.

Staff changes refresh open Stock screens through Supabase Realtime. A periodic refresh covers disconnects. Connect reads the same availability field; an older Android POS sees updates on its next sync. Unsent purchases, counts and adjustments are kept per staff account on the device and retried with the same operation ID. The displayed quantity remains the last synced POS amount until Supabase confirms the operation.

**Rollout:** Stock and POS build 10154 are published. Quantity writes turn on automatically after both known POS devices report the new sync build, matching quantities and no queued changes. Shared stock visibility, recipes, menu availability and costing don't wait for that switch. See the [cutover checklist](docs/shared-stock-cutover.md).

## How the numbers work

- **Price per unit** of an item: the newest purchase's price divided by its amount. Before any purchase has a price, the price typed on the item is used.
- **Serving cost:** each ingredient's amount times its price per unit, added up, plus the shop-wide wastage allowance.
- **What the shop keeps from a price (net):** prices include VAT. A VAT-registered shop keeps price / 1.12. Otherwise the percentage tax setting comes off (3% keeps 97 of every 100).
- **Profit and margin:** profit = net - cost; margin = profit / net.
- **Suggested price:** the lowest whole-peso price whose margin reaches the target margin.
- **Senior citizen and PWD:** 20% off. A VAT-registered shop takes the VAT out first (0.8 x price / 1.12).
- **Month:** profit = net sales - ingredient cost - fixed costs, where fixed costs include the buffer percentage. In the current month, fixed costs count only for the days so far.
- **Break-even:** the month's sales that cover the fixed costs: fixed costs divided by what each peso of sales leaves after tax and ingredients. The price check gives it in units of one item, rounded up, and per open day.
- **Payback:** the one-time cost divided by a full month's profit at the current pace.

## Database

| Table | Holds |
| --- | --- |
| `inventory` | POS ingredients, current quantity, base units, warning amount |
| `items`, `categories` | The shared menu and `items.is_available` |
| `recipe_mappings` | POS ingredient deductions per menu item and target |
| `orders`, `order_items` | Completed POS sales, including fulfilled Connect orders |
| `inv_item_details` | Stock-only pack and fallback-cost details linked to `inventory` |
| `inv_shared_moves` | Purchase, count, use and spoilage receipts |
| `inv_costs`, `inv_settings` | Fixed costs and costing settings |

Stock and costs are staff-only. The existing public menu read is unchanged. Staff writes through RPCs use stable operation IDs, lock the ingredient row for each change, and reject stale counts. Recipes check the exact previous target before replacing its lines. Legacy Android bulk uploads can't reverse explicitly managed recipe targets or sold-out changes. After cutover, Android sends explicit deltas and counts instead of re-uploading absolute inventory balances.

The original `20261207120000_inventory_and_costing.sql` tables remain intact for the old app. The additive shared migrations are `20261207130000_shared_stock_operations.sql` and `20261207140000_link_stock_app_to_pos.sql`, with rollback files under `supabase/rollbacks`. Once used, keep the operation history; disable the write gate or roll forward rather than dropping it.

## Building

- Rust stable with the `wasm32-unknown-unknown` target, and the Dioxus CLI (`dx`) 0.7.10.
- The Supabase address and publishable key are read at build time from `SUPABASE_URL` and `SUPABASE_PUBLISHABLE_KEY`.

```sh
cargo test -p costing --locked
cd app && dx serve --platform web
cd app && dx bundle --platform web --release
python3 scripts/stamp_sw.py target/dx/stock-app/release/web/public <build id>
```

`crates/costing` holds all the math with its tests and no web code. `app` is the Dioxus app.

## Deploying

GitHub Actions (`.github/workflows/ci.yml`) runs the costing tests, builds the web app, stamps the service worker with the commit, and on `main` uploads the build to the Cloudflare Pages project `brew-ni-cat-inventory`. It needs these repository secrets: `SUPABASE_URL`, `SUPABASE_PUBLISHABLE_KEY`, `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`.

`app/public/_headers` keeps the page and the service worker fresh and lets the hashed files under `/assets/` be cached for a year. With no `404.html`, Cloudflare Pages serves the app for every path, so links like `/item/...` open directly.
