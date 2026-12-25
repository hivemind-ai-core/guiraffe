//! The headless halves of the dialog, alert dialog, sheet and toast stack.
mod alert_dialog;
mod dialog;
mod sheet;
mod toast;

pub use alert_dialog::{
    AlertDialog, AlertDialogAction, AlertDialogBackdrop, AlertDialogCancel, AlertDialogClose,
    AlertDialogDescription, AlertDialogPopup, AlertDialogTitle, AlertDialogTrigger,
};
pub use dialog::{
    Dialog, DialogBackdrop, DialogChangeReason, DialogClose, DialogDescription, DialogHandle,
    DialogPopup, DialogTitle, DialogTrigger,
};
pub use sheet::Sheet;
pub use toast::{
    Toast, ToastAdvance, ToastManager, ToastMotion, ToastOptions, ToastStack, ToastStackState,
    ToastTransitionStatus,
};

pub(super) fn init(cx: &mut guiraffe_gpui::App) {
    dialog::init(cx);
    sheet::init(cx);
}
