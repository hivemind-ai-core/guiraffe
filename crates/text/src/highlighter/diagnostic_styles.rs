use crate::input::DiagnosticSeverity;
use gpui::{App, Hsla};

use guiraffe_core::ActiveTheme as _;

#[doc(hidden)]
pub fn diagnostic_background(severity: DiagnosticSeverity, cx: &App) -> Hsla {
    let status = &cx.theme().highlight.style.status;
    match severity {
        DiagnosticSeverity::Error => status.error_background(cx),
        DiagnosticSeverity::Warning => status.warning_background(cx),
        DiagnosticSeverity::Info => status.info_background(cx),
        DiagnosticSeverity::Hint => status.hint_background(cx),
    }
}

#[doc(hidden)]
pub fn diagnostic_foreground(severity: DiagnosticSeverity, cx: &App) -> Hsla {
    let status = &cx.theme().highlight.style.status;
    match severity {
        DiagnosticSeverity::Error => status.error(cx),
        DiagnosticSeverity::Warning => status.warning(cx),
        DiagnosticSeverity::Info => status.info(cx),
        DiagnosticSeverity::Hint => status.hint(cx),
    }
}

#[doc(hidden)]
pub fn diagnostic_border(severity: DiagnosticSeverity, cx: &App) -> Hsla {
    let status = &cx.theme().highlight.style.status;
    match severity {
        DiagnosticSeverity::Error => status.error_border(cx),
        DiagnosticSeverity::Warning => status.warning_border(cx),
        DiagnosticSeverity::Info => status.info_border(cx),
        DiagnosticSeverity::Hint => status.hint_border(cx),
    }
}
