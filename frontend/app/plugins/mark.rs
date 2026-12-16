use super::*;

// GitHub mark from Primer Octicons. See THIRD_PARTY_NOTICES.md.
#[component]
pub(super) fn Mark(provider: Provider) -> Element {
    rsx! {
        span {
            class: "plugin-mark",
            "data-brand": provider.key(),
            aria_hidden: "true",
            match provider {
                Provider::Gmail => rsx! {
                    svg { view_box: "0 0 32 32", fill: "none", stroke_width: "5",
                        path { stroke: "#4285f4", d: "M5 26V10" }
                        path { stroke: "#34a853", d: "M27 26V10" }
                        path {
                            stroke: "#ea4335",
                            stroke_linejoin: "round",
                            d: "M5 12V8l11 8 11-8v4",
                        }
                    }
                },
                Provider::GoogleDrive => rsx! {
                    svg { view_box: "0 0 32 32",
                        path { fill: "#0aa762", d: "M2 21 11 5h10L7 29z" }
                        path { fill: "#fbbc04", d: "M11 5h10l9 16h-10z" }
                        path { fill: "#4285f4", d: "M2 21h28l-5 8H7z" }
                    }
                },
                Provider::GoogleCalendar => rsx! {
                    span { class: "calendar-symbol", "31" }
                },
                Provider::OutlookCalendar | Provider::OutlookEmail => rsx! {
                    span { class: "outlook-symbol", "O" }
                },
                Provider::Dropbox => rsx! {
                    svg { view_box: "0 0 32 32", fill: "#1674ff",
                        path { d: "M1 9 9 4l7 5-7 5zM16 9l7-5 8 5-8 5zM1 19l8-5 7 5-7 5zM16 19l7-5 8 5-8 5zM9 26l7-5 7 5-7 5z" }
                    }
                },
                Provider::Slack => rsx! {
                    svg {
                        view_box: "0 0 32 32",
                        width: "32",
                        height: "32",
                        fill: "none",
                        stroke_width: "4",
                        stroke_linecap: "round",
                        path { stroke: "#2eb67d", d: "M13 5 9 27" }
                        path { stroke: "#e01e5a", d: "M23 5 19 27" }
                        path { stroke: "#36c5f0", d: "M6 11h21" }
                        path { stroke: "#ecb22e", d: "M5 21h21" }
                    }
                },
                Provider::Grafana => rsx! {
                    svg {
                        view_box: "0 0 32 32",
                        width: "32",
                        height: "32",
                        fill: "none",
                        stroke: "#e67918",
                        stroke_width: "3",
                        stroke_linecap: "round",
                        circle { cx: "16", cy: "16", r: "12" }
                        path { d: "M7 17h5l3-7 4 12 2-5h4" }
                    }
                },
                Provider::GitHub => rsx! {
                    svg {
                        view_box: "0 0 24 24",
                        width: "34",
                        height: "34",
                        fill: "currentColor",
                        path { d: "M10.226 17.284c-2.965-.36-5.054-2.493-5.054-5.256 0-1.123.404-2.336 1.078-3.144-.292-.741-.247-2.314.09-2.965.898-.112 2.111.36 2.83 1.01.853-.269 1.752-.404 2.853-.404 1.1 0 1.999.135 2.807.382.696-.629 1.932-1.1 2.83-.988.315.606.36 2.179.067 2.942.72.854 1.101 2 1.101 3.167 0 2.763-2.089 4.852-5.098 5.234.763.494 1.28 1.572 1.28 2.807v2.336c0 .674.561 1.056 1.235.786 4.066-1.55 7.255-5.615 7.255-10.646C23.5 6.188 18.334 1 11.978 1 5.62 1 .5 6.188.5 12.545c0 4.986 3.167 9.12 7.435 10.669.606.225 1.19-.18 1.19-.786V20.63a2.9 2.9 0 0 1-1.078.224c-1.483 0-2.359-.808-2.987-2.313-.247-.607-.517-.966-1.034-1.033-.27-.023-.359-.135-.359-.27 0-.27.45-.471.898-.471.652 0 1.213.404 1.797 1.235.45.651.921.943 1.483.943.561 0 .92-.202 1.437-.719.382-.381.674-.718.944-.943" }
                    }
                },
                _ => {
                    let letter = &provider.name()[..1];
                    rsx! {
                        span { class: "catalog-letter", "{letter}" }
                    }
                }
            }
        }
    }
}
