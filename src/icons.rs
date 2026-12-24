//! The Phosphor icons that `Hearth.Design` does not have.

/// The path data of an icon; empty for a name without one.
pub fn path(name: &str) -> &'static str {
    match name {
        "arrow-left" => path_data(include_str!("../assets/phosphor/arrow-left-bold.svg")),
        "arrow-right" => path_data(include_str!("../assets/phosphor/arrow-right-bold.svg")),
        "book-open" => path_data(include_str!("../assets/phosphor/book-open-bold.svg")),
        "books" => path_data(include_str!("../assets/phosphor/books-bold.svg")),
        "file" => path_data(include_str!("../assets/phosphor/file-bold.svg")),
        "magnifying-glass" => {
            path_data(include_str!("../assets/phosphor/magnifying-glass-bold.svg"))
        }
        "scroll" => path_data(include_str!("../assets/phosphor/scroll-bold.svg")),
        "sign-out" => path_data(include_str!("../assets/phosphor/sign-out-bold.svg")),
        "skip-back" => path_data(include_str!("../assets/phosphor/skip-back-bold.svg")),
        "skip-forward" => path_data(include_str!("../assets/phosphor/skip-forward-bold.svg")),
        "swap" => path_data(include_str!("../assets/phosphor/swap-bold.svg")),
        _ => "",
    }
}

fn path_data(svg: &'static str) -> &'static str {
    svg.split_once(" d=\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map_or("", |(path, _)| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_has_a_path() {
        for name in [
            "arrow-left",
            "arrow-right",
            "book-open",
            "books",
            "file",
            "magnifying-glass",
            "scroll",
            "sign-out",
            "skip-back",
            "skip-forward",
            "swap",
        ] {
            assert!(path(name).starts_with('M'), "{name}");
        }
        assert_eq!(path("unknown"), "");
    }
}
