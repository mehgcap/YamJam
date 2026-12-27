//! What wxWidgets leaves out for screen readers on Linux.

use std::ffi::{CString, c_char, c_int, c_void};

use wxdragon::prelude::WxWidget;

// Part of every GTK program, so linked already.
unsafe extern "C" {
    fn gtk_widget_get_accessible(widget: *mut c_void) -> *mut c_void;
    fn gtk_widget_get_can_focus(widget: *mut c_void) -> c_int;
    fn gtk_container_get_type() -> usize;
    fn gtk_container_forall(container: *mut c_void, each: extern "C" fn(*mut c_void, *mut c_void), data: *mut c_void);
    fn g_type_check_instance_is_a(instance: *mut c_void, kind: usize) -> c_int;
    fn atk_object_set_name(object: *mut c_void, name: *const c_char);
}

/// Names a list. wxWidgets' own way does nothing here, and the part with the focus, which a
/// screen reader reads, is inside the control.
pub fn name_list(list: &impl WxWidget, name: &str) {
    let widget = list.get_handle();
    if let Ok(name) = CString::new(name.replace('\0', ""))
        && !widget.is_null()
    {
        name_inside(widget, name.as_ptr().cast_mut().cast());
    }
}

extern "C" fn name_inside(widget: *mut c_void, name: *mut c_void) {
    // SAFETY: GTK hands over its own live widgets, on its thread, and `name` outlives the
    // call, which copies it.
    unsafe {
        if gtk_widget_get_can_focus(widget) != 0 {
            let accessible = gtk_widget_get_accessible(widget);
            if !accessible.is_null() {
                atk_object_set_name(accessible, name.cast_const().cast());
            }
        }
        if g_type_check_instance_is_a(widget, gtk_container_get_type()) != 0 {
            gtk_container_forall(widget, name_inside, name);
        }
    }
}
