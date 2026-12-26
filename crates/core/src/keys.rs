//! Fallible key bindings for the host operating system.

pub use guiraffe_gpui::InvalidBinding;
use guiraffe_gpui::{Action, App, KeyBinding};

/// Parse one binding for the host OS (`secondary-` resolves to ⌘ or Ctrl).
pub fn binding<A: Action>(
    keys: &str,
    action: A,
    context: Option<&str>,
    cx: &App,
) -> Result<KeyBinding, InvalidBinding> {
    KeyBinding::new(keys, action, context, cx.platform_info().os)
}

/// Register bindings, skipping (and returning) any that fail to parse, so one typo can't take
/// the app down. Callers decide whether to log, surface or assert on the errors.
pub fn bind_keys(
    bindings: Vec<Result<KeyBinding, InvalidBinding>>,
    cx: &mut App,
) -> Vec<InvalidBinding> {
    let mut ok = Vec::new();
    let mut errors = Vec::new();
    for b in bindings {
        match b {
            Ok(b) => ok.push(b),
            Err(e) => errors.push(e),
        }
    }
    cx.bind_keys(ok);
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    guiraffe_gpui::actions!(keys_test, [Probe]);

    #[test]
    fn invalid_specs_are_errors_not_panics_and_secondary_resolves() {
        let cx = guiraffe_gpui::TestAppContext::single();
        cx.update(|cx| {
            assert!(
                binding("secondary-k", Probe, None, cx).is_ok(),
                "secondary- resolves per OS"
            );
            assert!(binding("ctrl-shift-p", Probe, Some("Editor"), cx).is_ok());
            assert!(
                binding("foo-k", Probe, None, cx).is_err(),
                "unknown modifier is reported"
            );
            assert!(
                binding("  ", Probe, None, cx).is_err(),
                "empty spec would silently bind nothing"
            );
            let bad_ctx = binding("ctrl-k", Probe, Some("Editor &&"), cx);
            assert!(bad_ctx.is_err(), "malformed context predicate is reported");
            let errors = bind_keys(
                vec![
                    binding("ctrl-k", Probe, None, cx),
                    binding("foo-k", Probe, None, cx),
                ],
                cx,
            );
            assert_eq!(
                errors.len(),
                1,
                "the good binding still registers; the bad one is returned"
            );
            assert!(errors[0].to_string().contains("foo-k"));
        });
    }
}
