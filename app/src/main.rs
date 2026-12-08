//! Brew ni Cat Stock: the shop's stock, recipes and costs. A web app that installs to the home
//! screen on iPhone, iPad, Android, Mac and Windows, and keeps working without internet.

mod api;
mod data;
mod local;
mod model;
mod pages;
mod realtime;
mod ui;

use dioxus::prelude::*;
use pages::*;
use ui::Icon;

// Shipped as written: minifying for current browsers drops the -webkit- blur that
// Safari 17 on older Macs and iPhones still needs.
const CSS: Asset = asset!("/assets/app.css", AssetOptions::css().with_minify(false));

#[derive(Routable, Clone, PartialEq, Debug)]
#[rustfmt::skip]
pub enum Route {
    #[layout(Shell)]
        #[route("/")]
        StockPage {},
        #[route("/count")]
        CountPage {},
        #[route("/items/new")]
        NewItemPage {},
        #[route("/items/:id")]
        ItemPage { id: String },
        #[route("/recipes")]
        RecipesPage {},
        #[route("/recipes/:slug")]
        RecipePage { slug: String },
        #[route("/money")]
        MoneyPage {},
        #[route("/history")]
        HistoryPage {},
        #[route("/:..segments")]
        NotFound { segments: Vec<String> },
}

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let ctx = data::use_app_context();
    let signed_in = ctx.api.session.read().is_some();
    rsx! {
        document::Stylesheet { href: CSS }
        if !api::configured() {
            ui::Unconfigured {}
        } else if signed_in {
            Router::<Route> {}
        } else {
            SignInPage {}
        }
    }
}

/// Which bottom tab a page belongs to.
fn tab_of(route: &Route) -> usize {
    match route {
        Route::StockPage {} | Route::NewItemPage {} | Route::ItemPage { .. } => 0,
        Route::CountPage {} => 1,
        Route::RecipesPage {} | Route::RecipePage { .. } => 2,
        Route::MoneyPage {} => 3,
        Route::HistoryPage {} => 4,
        Route::NotFound { .. } => 9,
    }
}

#[component]
fn Shell() -> Element {
    let ctx = use_context::<data::Ctx>();
    let route = use_route::<Route>();
    // Remember the pages opened in this tab, so Back can return to the one before.
    use_effect(use_reactive((&route,), |(r,)| ui::track_page(r.to_string())));
    let current = tab_of(&route);
    let loaded = *ctx.loaded.read();
    let error = ctx.error.read().clone();
    // Each tab with whether its list is the page open now: tapping that one again scrolls back
    // to the top instead of opening it a second time.
    let tabs = [
        (Route::StockPage {}, "stock", "Stock"),
        (Route::CountPage {}, "count", "Count"),
        (Route::RecipesPage {}, "recipes", "Recipes"),
        (Route::MoneyPage {}, "money", "Money"),
        (Route::HistoryPage {}, "history", "History"),
    ]
    .map(|(to, icon, label)| (route == to, to, icon, label));
    // Where the tab lens sits (app.css), or no lens on a page outside the tabs.
    let on_tab = current < tabs.len();
    let lens = if on_tab { format!("--i: {current}") } else { String::new() };
    rsx! {
        div { class: "shell",
            ui::TopBar {}
            main { class: "page",
                if loaded {
                    Outlet::<Route> {}
                } else if let Some(e) = error {
                    div { class: "center-box",
                        h2 { "Couldn't load the stock" }
                        p { class: "muted", "{e}" }
                        button { class: "btn primary", onclick: move |_| ctx.reload(), "Try again" }
                    }
                } else {
                    ui::Spinner { text: "Loading the stock…" }
                }
            }
            nav {
                class: if on_tab { "tabs" } else { "tabs none" },
                style: "{lens}",
                aria_label: "Sections",
                for (i, (here, to, icon, label)) in tabs.into_iter().enumerate() {
                    Link {
                        key: "{label}",
                        class: if i == current { "tab on" } else { "tab" },
                        onclick_only: here,
                        onclick: move |_| {
                            if here {
                                ui::scroll_to_top();
                            }
                        },
                        to,
                        Icon { name: icon }
                        span { "{label}" }
                    }
                }
            }
            ui::Toast {}
        }
    }
}

#[component]
fn NotFound(segments: Vec<String>) -> Element {
    let path = segments.join("/");
    rsx! {
        document::Title { "Nothing here · Brew ni Cat Stock" }
        div { class: "center-box",
            h2 { "Nothing here" }
            p { class: "muted", "There's no page at /{path}." }
            Link { class: "btn primary", to: Route::StockPage {}, "Go to Stock" }
        }
    }
}
