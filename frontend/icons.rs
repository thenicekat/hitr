//! The same 24-unit stroke grid is used by both windows.
use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Symbol {
    Rail,
    Down,
    Search,
    Plus,
    Notes,
    Pin,
    Quote,
    Folder,
    Agent,
    Plugins,
    Back,
    Settings,
    Locked,
    Unlocked,
    History,
    Refresh,
    Copy,
    More,
    Send,
    Tune,
    Check,
    Terminal,
    File,
    Split,
    Rows,
    Close,
    Globe,
    Link,
    BulletList,
    NumberedList,
    Checkbox,
    TaskStack,
    Bell,
    Parameters,
    Headers,
    Braces,
    Key,
}

#[component]
pub fn Icon(symbol: Symbol) -> Element {
    use Symbol::*;
    let d = match symbol {
        Rail => "M9 4v16",
        Down => "m6 9 6 6 6-6",
        Search => "M17 10.5a6.5 6.5 0 1 1-13 0 6.5 6.5 0 1 1 13 0ZM15.5 15.5 21 21",
        Plus => "M5 12h14M12 5v14",
        Pin => "m14 3 7 7-2 2-2-1-4 5v3l-8-8h3l5-4-1-2ZM9 15l-6 6",
        Quote => "M4 6h6v6l-4 6H4l3-6H4ZM14 6h6v6l-4 6h-2l3-6h-3Z",
        Notes => "M6 2h12q2 0 2 2v16q0 2-2 2H6q-2 0-2-2V4q0-2 2-2ZM8 9h8M8 14h8",
        Folder => "M3 7V6q0-2 2-2h5l3 3h6q2 0 2 2v9q0 2-2 2H5q-2 0-2-2ZM3 9h18",
        Plugins => {
            "M4 8V5q0-1 1-1h4a3 3 0 0 1 6 0h4q1 0 1 1v4a3 3 0 0 1 0 6v4q0 1-1 1h-4a3 3 0 0 0-6 0H5q-1 0-1-1v-4a3 3 0 0 0 0-6Z"
        }
        Back => "M14 6l-6 6 6 6",
        Agent => "M12 3 21 8v9l-9 5-9-5V8ZM3 8l9 5 9-5M12 13v9M7.5 5.5l9 5",
        Settings => {
            "M3 7h9m6 0h3M3 17h3m6 0h9M18 7a3 3 0 1 1-6 0 3 3 0 1 1 6 0ZM12 17a3 3 0 1 1-6 0 3 3 0 1 1 6 0Z"
        }
        Locked => "M7 10V7a5 5 0 0 1 10 0v3",
        Unlocked => "M7 10V7a5 5 0 0 1 9.8-1.4",
        Refresh => "M20 4v6h-6M4 20v-6h6M4 9a8 8 0 0 1 14-2l2 3M20 15a8 8 0 0 1-14 2l-2-3",
        History => "M3 5v5h5M3 10a9 9 0 1 1 .5 6M12 7v5l3 2",
        Copy => {
            "M10 8h9q2 0 2 2v9q0 2-2 2h-9q-2 0-2-2v-9q0-2 2-2ZM4 16Q3 16 3 14V5Q3 3 5 3H14Q16 3 16 4"
        }
        Parameters => "M4 7h5m4 0h7M4 17h7m4 0h5M9 5v4m6 6v4",
        Headers => "M4 6h16M4 12h16M4 18h10",
        Braces => {
            "M9 3C7 3 7 4 7 6v2c0 2-1 4-3 4 2 0 3 2 3 4v2c0 2 0 3 2 3M15 3c2 0 2 1 2 3v2c0 2 1 4 3 4-2 0-3 2-3 4v2c0 2 0 3-2 3"
        }
        Key => "M14 8a4 4 0 1 1 1 2.65L9 17H6v3H3v-3l8.35-8.35A4 4 0 0 1 14 8Z",
        More => "M5 12h.1m6.9 0h.1m6.9 0h.1",
        Send => "M4 12h16M13 5l7 7-7 7",
        Tune => {
            "M12 3v3M3 12h3M18 12h3M12 18v3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M5.6 18.4l2.1-2.1M16.3 7.7l2.1-2.1M18 12a6 6 0 1 1-12 0 6 6 0 0 1 12 0ZM14 12a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z"
        }
        Check => "m5 12 4 4L19 6",
        Terminal => "m6 9 3 3-3 3m6 0h5",
        File => "M14 2H6q-2 0-2 2v16q0 2 2 2h12q2 0 2-2V8Zm0 0v6h6M10 12l-2 3 2 3m4-6 2 3-2 3",
        Split => "M12 4v16",
        Rows => "M3 12h18",
        Close => "m6 6 12 12M18 6 6 18",
        Globe => "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM3 12h18M12 3c-5 5-5 13 0 18 5-5 5-13 0-18Z",
        Link => {
            "M10 13a5 5 0 0 0 7 .1l3-3a5 5 0 0 0-7-7l-2 2M14 11a5 5 0 0 0-7-.1l-3 3a5 5 0 0 0 7 7l2-2"
        }
        BulletList => "M4 6h.1M4 12h.1M4 18h.1M9 6h11M9 12h11M9 18h11",
        NumberedList => "M4 5h1v5M4 10h2M4 14a1.5 1.5 0 1 1 2 2l-2 3h3M10 7h10M10 17h10",
        Checkbox => "M6 4h12q2 0 2 2v12q0 2-2 2H6q-2 0-2-2V6q0-2 2-2Z",
        TaskStack => "M4 4h6v6H4zM4 14h6v6H4zM7 10v4M14 7h6m-6 10h6",
        Bell => "M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9M10 21h4",
    };
    rsx! {
        svg {
            class: "glyph",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: if symbol == More { "3.5" } else { "1.75" },
            stroke_linejoin: "round",
            stroke_linecap: "round",
            "aria-hidden": "true",
            if matches!(symbol, Locked | Unlocked) {
                rect {
                    x: "4",
                    y: "10",
                    width: "16",
                    height: "11",
                    rx: "3",
                }
                path { d: "M12 14v3" }
            } else if matches!(symbol, Rail | Split | Rows | Terminal) {
                rect {
                    x: "2.5",
                    y: "4",
                    width: "19",
                    height: "16",
                    rx: "3",
                }
            }
            path { d }
        }
    }
}
