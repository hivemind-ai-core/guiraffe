//! Toast service. Reusing an ID updates its message, position and lifetime in place.
use crate::{
    OverlayError, OverlayHost,
    toast::{Toast, ToastId},
};
use guiraffe_gpui::{App, Window};
pub fn show(window: &mut Window, cx: &mut App, toast: Toast) -> Result<(), OverlayError> {
    OverlayHost::notify(window, cx, toast)
}
pub fn update(window: &mut Window, cx: &mut App, toast: Toast) -> Result<(), OverlayError> {
    show(window, cx, toast)
}
fn percentage(value: f32) -> f32 {
    if value.is_nan() {
        0.
    } else {
        value.clamp(0., 100.)
    }
}

/// Show a persistent toast with a job progress bar instead of a countdown.
/// The percentage is clamped to 0..=100. NaN means zero. At completion,
/// call [`update`] with a normal toast of the same ID to start its timer.
///
/// ```no_run
/// use guiraffe_overlays::{notifications, toast::{Toast, ToastId}, OverlayError};
/// # fn example(window: &mut guiraffe_gpui::Window, cx: &mut guiraffe_gpui::App) -> Result<(), OverlayError> {
/// let id = ToastId(7);
/// notifications::show_progress(window, cx, Toast::new(id, "Uploading"), 0.)?;
/// notifications::set_progress(window, cx, id, 42.)?;
/// notifications::update(window, cx, Toast::new(id, "Uploaded"))?;
/// # Ok(()) }
/// ```
pub fn show_progress(
    window: &mut Window,
    cx: &mut App,
    toast: Toast,
    percent: f32,
) -> Result<(), OverlayError> {
    OverlayHost::show_toast(window, cx, toast, Some(percentage(percent)))
}

/// Change only the job bar, including while queued. Returns false if the ID
/// no longer identifies a job. A late update never brings a dismissed toast back.
pub fn set_progress(
    window: &Window,
    cx: &mut App,
    id: ToastId,
    percent: f32,
) -> Result<bool, OverlayError> {
    let host = OverlayHost::entity(window, cx)?;
    let Some(job) = host.read(cx).job(id) else {
        return Ok(false);
    };
    let percent = percentage(percent);
    if job.read(cx).percent != percent {
        job.update(cx, |job, cx| {
            job.percent = percent;
            cx.notify();
        });
    }
    Ok(true)
}

pub fn hide(window: &mut Window, cx: &mut App, id: ToastId) -> Result<(), OverlayError> {
    OverlayHost::dismiss_toast(window, cx, id)
}
pub fn clean(window: &mut Window, cx: &mut App) -> Result<(), OverlayError> {
    OverlayHost::clear_toasts(window, cx)
}
pub fn set_limit(window: &mut Window, cx: &mut App, limit: usize) -> Result<(), OverlayError> {
    OverlayHost::toast_limit(window, cx, limit)
}

#[cfg(test)]
mod tests {
    #[test]
    fn job_percentage_stays_in_range() {
        for (value, expected) in [
            (f32::NAN, 0.),
            (-1., 0.),
            (25.5, 25.5),
            (110., 100.),
            (f32::INFINITY, 100.),
        ] {
            assert_eq!(super::percentage(value), expected);
        }
    }
}
