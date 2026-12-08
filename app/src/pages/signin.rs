use dioxus::prelude::*;

use crate::api;
use crate::data::Ctx;

#[component]
pub fn SignInPage() -> Element {
    let ctx = use_context::<Ctx>();
    let mut email = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut show = use_signal(|| false);
    let waiting = ctx.outbox.read().len();

    let submit = move |e: FormEvent| {
        e.prevent_default();
        if busy() {
            return;
        }
        let address = email().trim().to_string();
        let secret = password();
        if address.is_empty() || secret.is_empty() {
            error.set(Some("Enter the email and the password.".into()));
            return;
        }
        busy.set(true);
        error.set(None);
        // Hide the password again, so the browser offers to save it as a password.
        show.set(false);
        spawn(async move {
            match api::sign_in(&address, &secret).await {
                Ok(session) => {
                    password.set(String::new());
                    busy.set(false);
                    ctx.signed_in(session);
                }
                Err(e) => {
                    error.set(Some(e.to_string()));
                    busy.set(false);
                }
            }
        });
    };

    rsx! {
        document::Title { "Sign in · Brew ni Cat Stock" }
        div { class: "signin",
            form { class: "card signin-card", onsubmit: submit,
                img { class: "signin-logo", src: "/icons/icon-192.png", alt: "" }
                h1 { "Brew ni Cat Stock" }
                p { class: "muted", "Sign in with a staff account, the same one used for the POS." }
                label { class: "field",
                    span { "Email" }
                    input {
                        r#type: "email",
                        autocomplete: "username",
                        inputmode: "email",
                        value: "{email}",
                        oninput: move |e| email.set(e.value()),
                    }
                }
                div { class: "field",
                    label { r#for: "password", "Password" }
                    div { class: "password-box",
                        input {
                            id: "password",
                            r#type: if show() { "text" } else { "password" },
                            autocomplete: "current-password",
                            autocapitalize: "off",
                            spellcheck: "false",
                            value: "{password}",
                            oninput: move |e| password.set(e.value()),
                        }
                        button {
                            class: "btn link reveal",
                            r#type: "button",
                            aria_label: if show() { "Hide password" } else { "Show password" },
                            aria_controls: "password",
                            onclick: move |_| show.set(!show()),
                            if show() { "Hide" } else { "Show" }
                        }
                    }
                }
                if let Some(msg) = error() {
                    p { class: "error-text", role: "alert", "{msg}" }
                }
                if waiting > 0 {
                    p { class: "small warn-text",
                        "{waiting} entries from before are still on this device. They send after you sign in."
                    }
                }
                button { class: "btn primary wide", r#type: "submit", disabled: busy(),
                    if busy() { "Signing in…" } else { "Sign in" }
                }
            }
        }
    }
}
