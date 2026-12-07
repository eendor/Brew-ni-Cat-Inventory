# Brew ni Cat Stock

Stock counts, recipes and costing for the shop. I built it for the owner, separate from the POS app and from Connect. It reads the POS menu and sales from the shop's database but never changes them.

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

Everything is entered by hand first. POS sales only take stock off an item when "Take POS sales off the amount" is on for it, which is for things the recipes cover, like milk and cups.

- **Stock:** every item with what should be on the shelf, in packs and loose units. Items at or under their warning amount are marked.
- **An item:** record bought (with the price paid), counted, used or spoiled. Every entry stays in the history. A mistake is voided, not deleted.
- **Count:** a stocktake of many items at once. It shows the difference from what the app expected.
- **History:** all entries, newest first.
- **Recipes:** what one serving uses, per POS item, size and flavor. A flavor can have its own recipe; otherwise "All flavors" covers it. Extras (add-ons the POS writes on a line) and new menu ideas (rice meals, pizza, new drinks) have recipes too. The list shows what sold in the last 30 days with no recipe.
- **Money:** the month's sales, what the sold items' ingredients cost, fixed costs, profit, break-even and payback. A price check works out the margin and a suggested price for any cost and price.

Entries made offline are kept on the device and sent in order when it's back online.

## How the numbers work

- **Price per unit** of an item: the newest purchase's price divided by its amount. Before any purchase has a price, the price typed on the item is used.
- **Serving cost:** each ingredient's amount times its price per unit, added up, plus the recipe's wastage percentage.
- **What the shop keeps from a price (net):** prices include VAT. A VAT-registered shop keeps price / 1.12. Otherwise the percentage tax setting comes off (3% keeps 97 of every 100).
- **Profit and margin:** profit = net - cost; margin = profit / net.
- **Suggested price:** the lowest whole-peso price whose margin reaches the target margin.
- **Senior citizen and PWD:** 20% off. A VAT-registered shop takes the VAT out first (0.8 x price / 1.12).
- **Month:** profit = net sales - ingredient cost - fixed costs, where fixed costs include the buffer percentage. In the current month, fixed costs count only for the days so far.
- **Break-even:** the month's sales that cover the fixed costs: fixed costs divided by what each peso of sales leaves after tax and ingredients. The price check gives it in units of one item, rounded up, and per open day.
- **Payback:** the one-time cost divided by a full month's profit at the current pace.

## Database

The tables live in the shop's Supabase project beside the POS tables. Their names start with `inv_`:

| Table | Holds |
| --- | --- |
| `inv_items` | Things on the shelf, their unit, pack size, warning amount |
| `inv_moves` | Bought, counted, used and spoiled entries |
| `inv_recipes`, `inv_recipe_lines` | Recipes and their ingredients |
| `inv_costs` | Monthly fixed costs |
| `inv_settings` | Tax, buffer, target margin, open days, one-time cost |

Only staff can read or change them. Entries can be added and voided, never edited or deleted. `inv_save_recipe` saves a recipe and its lines in one step.

The migration is `supabase/migrations/20261207120000_inventory_and_costing.sql` and its undo is `supabase/rollbacks/20261207120000_inventory_and_costing.sql`. I apply it by hand, in one all-or-nothing request, only with an OK, since the database is the live shop's. I don't record it in Connect's migration history, because it belongs to this repo. To check whether it's applied: `select to_regclass('public.inv_items');`.

Until it is applied, the app says the stock tables aren't in the database yet.

## Building

- Rust stable with the `wasm32-unknown-unknown` target, and the Dioxus CLI (`dx`) 0.7.10.
- The Supabase address and publishable key are read at build time from `SUPABASE_URL` and `SUPABASE_PUBLISHABLE_KEY`.

```sh
cargo test -p costing
cd app && dx serve --platform web
cd app && dx bundle --platform web --release
python3 scripts/stamp_sw.py target/dx/stock-app/release/web/public <build id>
```

`crates/costing` holds all the math with its tests and no web code. `app` is the Dioxus app.

## Deploying

GitHub Actions (`.github/workflows/ci.yml`) runs the costing tests, builds the web app, stamps the service worker with the commit, and on `main` uploads the build to the Cloudflare Pages project `brew-ni-cat-inventory`. It needs these repository secrets: `SUPABASE_URL`, `SUPABASE_PUBLISHABLE_KEY`, `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`.

`app/public/_headers` keeps the page and the service worker fresh and lets the hashed files under `/assets/` be cached for a year. With no `404.html`, Cloudflare Pages serves the app for every path, so links like `/item/...` open directly.
