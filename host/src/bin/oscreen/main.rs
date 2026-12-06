use serde::{Deserialize, Serialize};

fn main() {}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Extent {
    width: u32,
    height: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Output {
    name: String,
    active: bool,
    #[serde(default)]
    scale: Option<f64>,
    #[serde(default)]
    current_mode: Option<Extent>,
    #[serde(default)]
    rect: Option<Extent>,
}

fn is_headless(name: &str) -> bool {
    name.strip_prefix("HEADLESS-")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
}

fn is_nested(name: &str) -> bool {
    name.starts_with("WL-") || name.starts_with("X11-")
}

fn is_physical(name: &str) -> bool {
    name != "FALLBACK" && !name.starts_with("HEADLESS-") && !is_nested(name)
}

fn select_source<'a>(
    outputs: &'a [Output],
    owned_headless: &str,
    preferred_physical: Option<&str>,
) -> Option<&'a Output> {
    let active_physical = || {
        outputs
            .iter()
            .filter(|output| output.active && is_physical(&output.name))
    };
    active_physical()
        .find(|output| Some(output.name.as_str()) == preferred_physical)
        .or_else(|| active_physical().min_by_key(|output| &output.name))
        .or_else(|| {
            outputs
                .iter()
                .find(|output| output.active && output.name == owned_headless)
        })
}

fn new_headless<'a>(
    _before: &[Output],
    _now: &'a [Output],
) -> Result<Option<&'a Output>, &'static str> {
    Ok(None)
}

fn ready(_output: &Output) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(name: &str, active: bool) -> Output {
        Output {
            name: name.into(),
            active,
            scale: Some(1.5),
            current_mode: Some(Extent { width: 1920, height: 1080 }),
            rect: Some(Extent { width: 1280, height: 720 }),
        }
    }

    fn name(output: Option<&Output>) -> Option<&str> {
        output.map(|output| output.name.as_str())
    }

    #[test]
    fn selects_owned_virtual_before_and_after_the_last_physical_output() {
        let mut outputs = [
            output("HEADLESS-2", true),
            output("HEADLESS-1", true),
            output("DP-1", false),
        ];
        assert_eq!(name(select_source(&outputs, "HEADLESS-1", None)), Some("HEADLESS-1"));
        outputs[2].active = true;
        assert_eq!(name(select_source(&outputs, "HEADLESS-1", None)), Some("DP-1"));
        outputs[2].active = false;
        assert_eq!(name(select_source(&outputs, "HEADLESS-1", None)), Some("HEADLESS-1"));
    }

    #[test]
    fn configured_physical_wins_otherwise_fallback_is_order_independent() {
        let outputs = [
            output("HDMI-A-1", true),
            output("DP-2", true),
            output("HEADLESS-1", true),
        ];
        assert_eq!(name(select_source(&outputs, "HEADLESS-1", Some("HDMI-A-1"))), Some("HDMI-A-1"));
        assert_eq!(name(select_source(&outputs, "HEADLESS-1", Some("DP-9"))), Some("DP-2"));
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

    #[test]
    fn claims_only_one_new_real_headless_output() {
        let before = [output("HEADLESS-4", true), output("DP-1", true)];
        let after = [
            before[0].clone(),
            output("WL-1", true),
            output("HEADLESS-5", true),
            output("HEADLESS-not-a-connector", true),
        ];
        assert_eq!(name(new_headless(&before, &after).unwrap()), Some("HEADLESS-5"));
        assert_eq!(new_headless(&before, &after[..2]).unwrap(), None);
        assert!(new_headless(&before, &[output("HEADLESS-5", true), output("HEADLESS-6", true)]).is_err());
    }

    #[test]
    fn ready_requires_confirmed_physical_mode_scale_and_logical_size() {
        let valid = output("HEADLESS-1", true);
        assert!(ready(&valid));
        assert!(!ready(&Output { active: false, ..valid.clone() }));
        assert!(!ready(&Output { scale: Some(1.0), ..valid.clone() }));
        assert!(!ready(&Output { current_mode: None, ..valid.clone() }));
        assert!(!ready(&Output { rect: None, ..valid }));
    }
}
