fn main() {}

struct Output<'a> {
    name: &'a str,
    active: bool,
}

fn select_source<'a>(
    _outputs: &'a [Output<'a>],
    _owned_headless: &str,
    _preferred_physical: Option<&str>,
) -> Option<&'a str> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(name: &str, active: bool) -> Output<'_> {
        Output { name, active }
    }

    #[test]
    fn selects_owned_virtual_before_and_after_the_last_physical_output() {
        let mut outputs = [
            output("HEADLESS-2", true),
            output("HEADLESS-1", true),
            output("DP-1", false),
        ];
        assert_eq!(select_source(&outputs, "HEADLESS-1", None), Some("HEADLESS-1"));
        outputs[2].active = true;
        assert_eq!(select_source(&outputs, "HEADLESS-1", None), Some("DP-1"));
        outputs[2].active = false;
        assert_eq!(select_source(&outputs, "HEADLESS-1", None), Some("HEADLESS-1"));
    }

    #[test]
    fn configured_physical_wins_otherwise_fallback_is_order_independent() {
        let outputs = [
            output("HDMI-A-1", true),
            output("DP-2", true),
            output("HEADLESS-1", true),
        ];
        assert_eq!(select_source(&outputs, "HEADLESS-1", Some("HDMI-A-1")), Some("HDMI-A-1"));
        assert_eq!(select_source(&outputs, "HEADLESS-1", Some("DP-9")), Some("DP-2"));
    }

    #[test]
    fn no_source_when_own_virtual_is_unavailable_and_only_foreign_virtuals_exist() {
        let outputs = [
            output("HEADLESS-1", false),
            output("HEADLESS-2", true),
            output("FALLBACK", true),
            output("WL-1", true),
            output("X11-1", true),
        ];
        assert_eq!(select_source(&outputs, "HEADLESS-1", Some("WL-1")), None);
    }
}
