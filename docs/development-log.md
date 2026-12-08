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

## 2026-12-08: Usability pass

I went through every screen and checked it against the usual human–computer interaction rules: show the system's state, let people undo or back out, don't make them remember things, and make sure keyboards and screen readers work.

- **Back returns to the page you came from.** If you open an item from Count, Back now goes to Count rather than Stock, and a long list comes back scrolled to where you left it. If the app was opened straight on a page, Back still goes to the parent page and never leaves the app. Saving a new item replaces the form in the history, so Back doesn't reopen an empty form.
- **Recipe drafts survive leaving the page.** An unsaved recipe stays on the device until you save or discard it, and the page says so. If the POS changed the same target in the meantime, the existing warning asks you to review it before you save.
- **Counting by keyboard.** On the Count page, Enter (Next on a phone keyboard) moves to the next box, and the last box closes the keyboard.
- **Sign-in** has a Show/Hide password button. The password is hidden again when the form is sent, so the browser still offers to save it.
- **The account menu** closes with Escape, by tapping outside it, or when you open another page. Focus moves into the menu and back to the Account button, so it works with a keyboard in every browser.
- **Screen readers.** Icon-only buttons have names, decorative icons are hidden, the filter chips and entry type buttons report which one is on, the sync status is announced when it changes, and each page names the browser tab.
- **Touch and sight.** Every button is at least 44 px tall. The search icon sits inside the box instead of above it, and two number boxes that had lost their styling look like the rest. The light theme's amber warning text is darker, so it reaches at least 4.5:1 contrast wherever it appears. If the device asks for less motion, loading pulses instead of spinning.

## 2026-12-08: Setup guide and Liquid Glass

The shop isn't VAT-registered, and the app was already set that way, so the costs were right. What's missing is the shop's own data: prices, recipes and fixed costs. I'd rather the owner enters these himself than have me guess them, so the app now walks him through it.

- **A setup guide on the Stock page.** It has three steps and a progress bar: prices and pack sizes, recipes, and rent, wages and bills. Each step opens the page where it's entered, at the first item or menu item that still needs it. The guide also shows how tax is set and where new dishes and ingredients get added. It can be hidden, and a button at the bottom of the Stock page brings it back. Once all three steps are done, it goes away.
- **One after another.** An item without a price opens with Edit details already expanded, and after saving, a button goes straight to the next item without a price. Recipes have the same "Next without a recipe" button. These replace the page in the history, so Back still returns to where you started.
- **Tax wording.** Money now says "Not VAT-registered" and whether a percentage tax rate has been entered.
- **Liquid Glass.** The look matches the POS tablet: a light Alabaster or dark Obsidian background with soft mint, gold and rose glows, the POS emerald as the accent, and floating frosted bars that blur what scrolls under them. Cards are translucent with 22 px corners. I checked every text colour at 4.5:1 or better over every glow, card and bar, in both themes.
- **Fallbacks.** If a device asks for less transparency or more contrast, the surfaces turn solid. Without blur support the bars turn solid too, and high-contrast modes keep the shapes and outline the selected tab. The stylesheet ships unminified, because the minifier dropped the `-webkit-` blur that Safari 17 still needs.
- On narrow phones, a warning in the top bar hides the "Stock" wordmark so the whole message fits.

## 2026-12-08: Fonts, motion, Light and Dark

- **Type.** Macs, iPhones and iPads show San Francisco (SF Pro), which they have built in. Apple's licence doesn't let websites ship SF Pro, so Windows and Android get Inter, a free screen font that looks close to it. I cut Inter down to Latin letters and the peso sign (46 KB). The app serves it itself and caches it for offline use. Figures in lists and totals keep an even width, so they don't jiggle as they change.
- **Light, Dark or Auto.** The account menu has an Appearance choice. Auto follows the device. The choice is kept on each device and applied before the first paint, so the app never flashes the other colours. Where the browser supports it, switching cross-fades.
- **Motion.** Each screen rises in as it opens. The tab lens and the entry-type lens slide to the new choice. Buttons sink in when pressed and spring back. The setup bar fills in, the account menu pops open from its button, a new sync status fades in, and the save message rises in and fades out. If the device asks for less motion, all of this is off.
- **Quality of life.**
  - Tapping the open tab again scrolls back to the top.
  - On a computer, `/` jumps to the search box. A key hint shows until the box is in use.
  - On phones and tablets, the tabs step aside while you type, to leave room above the keyboard.
  - The box you're typing in gets a soft green ring.
  - Hover highlights only show with a mouse or trackpad, so a tap doesn't leave a button lit. Pressed rows and buttons now light up on iPhone and iPad too.
  - Live shows a green dot, and screen readers announce each save message.
