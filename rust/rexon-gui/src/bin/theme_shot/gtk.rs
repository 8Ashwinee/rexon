// `gtk` mode: a form made of real GTK 3 widgets in a `GtkOffscreenWindow` —
// the window never goes on screen, and the frame is its own drawing
// (`gtk_widget_draw` into a cairo surface with scaling, the fallback path
// is `gtk_offscreen_window_get_pixbuf`). The theme is set by the
// environment (`GTK_THEME` and our own `XDG_DATA_HOME` — the core decides,
// `widget_shot::helper_env`).
//
// Why GTK is opened with `dlopen` rather than with a wrapper crate: the
// GTK 3 wrappers for Rust (gtk-rs 0.18) are no longer developed and pull
// dozens of crates and the GTK headers into the build; we need some thirty
// functions with pointers and numbers. Without the GTK 3 library on the
// machine the helper honestly answers with code 5, and the tile gets a
// drawn sample. GTK is LGPL: loading at run time, a separate process.

use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};

use rexon_core::widget_shot::HelperArgs;

type W = *mut c_void;

const NO_GTK: i32 = 5;
const SAVE_FAILED: i32 = 4;

/// Table of GTK 3 functions taken from the library.
struct Gtk {
    init_check: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) -> c_int,
    offscreen_window_new: unsafe extern "C" fn() -> W,
    offscreen_window_get_pixbuf: unsafe extern "C" fn(W) -> W,
    widget_set_size_request: unsafe extern "C" fn(W, c_int, c_int),
    widget_set_hexpand: unsafe extern "C" fn(W, c_int),
    widget_set_vexpand: unsafe extern "C" fn(W, c_int),
    widget_set_sensitive: unsafe extern "C" fn(W, c_int),
    widget_get_style_context: unsafe extern "C" fn(W) -> W,
    style_context_add_class: unsafe extern "C" fn(W, *const c_char),
    widget_show_all: unsafe extern "C" fn(W),
    widget_queue_draw: unsafe extern "C" fn(W),
    container_add: unsafe extern "C" fn(W, W),
    container_set_border_width: unsafe extern "C" fn(W, c_uint),
    box_new: unsafe extern "C" fn(c_int, c_int) -> W,
    box_pack_start: unsafe extern "C" fn(W, W, c_int, c_int, c_uint),
    grid_new: unsafe extern "C" fn() -> W,
    grid_attach: unsafe extern "C" fn(W, W, c_int, c_int, c_int, c_int),
    grid_set_row_spacing: unsafe extern "C" fn(W, c_uint),
    grid_set_column_spacing: unsafe extern "C" fn(W, c_uint),
    grid_set_column_homogeneous: unsafe extern "C" fn(W, c_int),
    notebook_new: unsafe extern "C" fn() -> W,
    notebook_append_page: unsafe extern "C" fn(W, W, W) -> c_int,
    label_new: unsafe extern "C" fn(*const c_char) -> W,
    button_new_with_label: unsafe extern "C" fn(*const c_char) -> W,
    check_button_new_with_label: unsafe extern "C" fn(*const c_char) -> W,
    radio_button_new_with_label: unsafe extern "C" fn(*mut c_void, *const c_char) -> W,
    toggle_button_set_active: unsafe extern "C" fn(W, c_int),
    combo_box_text_new: unsafe extern "C" fn() -> W,
    combo_box_text_append_text: unsafe extern "C" fn(W, *const c_char),
    combo_box_set_active: unsafe extern "C" fn(W, c_int),
    entry_new: unsafe extern "C" fn() -> W,
    entry_set_text: unsafe extern "C" fn(W, *const c_char),
    spin_button_new_with_range: unsafe extern "C" fn(f64, f64, f64) -> W,
    spin_button_set_value: unsafe extern "C" fn(W, f64),
    scale_new_with_range: unsafe extern "C" fn(c_int, f64, f64, f64) -> W,
    scale_set_draw_value: unsafe extern "C" fn(W, c_int),
    range_set_value: unsafe extern "C" fn(W, f64),
    progress_bar_new: unsafe extern "C" fn() -> W,
    progress_bar_set_fraction: unsafe extern "C" fn(W, f64),
    switch_new: unsafe extern "C" fn() -> W,
    switch_set_active: unsafe extern "C" fn(W, c_int),
    adjustment_new: unsafe extern "C" fn(f64, f64, f64, f64, f64, f64) -> W,
    scrollbar_new: unsafe extern "C" fn(c_int, W) -> W,
    events_pending: unsafe extern "C" fn() -> c_int,
    main_iteration_do: unsafe extern "C" fn(c_int) -> c_int,
    pixbuf_get_width: unsafe extern "C" fn(W) -> c_int,
    pixbuf_get_height: unsafe extern "C" fn(W) -> c_int,
    pixbuf_new: unsafe extern "C" fn(c_int, c_int, c_int, c_int, c_int) -> W,
    pixbuf_fill: unsafe extern "C" fn(W, u32),
    pixbuf_scale: unsafe extern "C" fn(W, W, c_int, c_int, c_int, c_int, f64, f64, f64, f64, c_int),
    pixbuf_savev: unsafe extern "C" fn(
        W,
        *const c_char,
        *const c_char,
        *mut *mut c_char,
        *mut *mut c_char,
        *mut *mut c_void,
    ) -> c_int,
    object_unref: unsafe extern "C" fn(W),
    widget_get_allocated_width: unsafe extern "C" fn(W) -> c_int,
    widget_get_allocated_height: unsafe extern "C" fn(W) -> c_int,
    widget_draw: unsafe extern "C" fn(W, W),
    pixbuf_get_from_surface: unsafe extern "C" fn(W, c_int, c_int, c_int, c_int) -> W,
    cairo_image_surface_create: unsafe extern "C" fn(c_int, c_int, c_int) -> W,
    cairo_create: unsafe extern "C" fn(W) -> W,
    cairo_scale: unsafe extern "C" fn(W, f64, f64),
    cairo_destroy: unsafe extern "C" fn(W),
    cairo_surface_destroy: unsafe extern "C" fn(W),
    widget_set_state_flags: unsafe extern "C" fn(W, c_int, c_int),
    widget_set_halign: unsafe extern "C" fn(W, c_int),
    widget_set_valign: unsafe extern "C" fn(W, c_int),
    widget_set_margin_start: unsafe extern "C" fn(W, c_int),
    label_set_xalign: unsafe extern "C" fn(W, f32),
    label_set_max_width_chars: unsafe extern "C" fn(W, c_int),
    label_set_ellipsize: unsafe extern "C" fn(W, c_int),
    image_new_from_surface: unsafe extern "C" fn(W) -> W,
    pixbuf_new_from_file_at_size: unsafe extern "C" fn(*const c_char, c_int, c_int, *mut W) -> W,
    cairo_surface_create_from_pixbuf: unsafe extern "C" fn(W, c_int, W) -> W,
    button_new_from_icon_name: unsafe extern "C" fn(*const c_char, c_int) -> W,
    separator_new: unsafe extern "C" fn(c_int) -> W,
    list_box_new: unsafe extern "C" fn() -> W,
    list_box_insert: unsafe extern "C" fn(W, W, c_int),
    list_box_get_row_at_index: unsafe extern "C" fn(W, c_int) -> W,
    list_box_select_row: unsafe extern "C" fn(W, W),
    flow_box_new: unsafe extern "C" fn() -> W,
    flow_box_insert: unsafe extern "C" fn(W, W, c_int),
    flow_box_get_child_at_index: unsafe extern "C" fn(W, c_int) -> W,
    flow_box_select_child: unsafe extern "C" fn(W, W),
    flow_box_set_min_children_per_line: unsafe extern "C" fn(W, c_uint),
    flow_box_set_max_children_per_line: unsafe extern "C" fn(W, c_uint),
    flow_box_set_homogeneous: unsafe extern "C" fn(W, c_int),
    flow_box_set_row_spacing: unsafe extern "C" fn(W, c_uint),
    flow_box_set_column_spacing: unsafe extern "C" fn(W, c_uint),
}

const HORIZONTAL: c_int = 0;
const VERTICAL: c_int = 1;
/// `GDK_INTERP_HYPER` — the best downscaling.
const INTERP_HYPER: c_int = 3;
/// `CAIRO_FORMAT_ARGB32`.
const CAIRO_FORMAT_ARGB32: c_int = 0;

impl Gtk {
    /// The GTK 3 library and all needed functions; if something is missing —
    /// `None`.
    fn load() -> Option<Gtk> {
        // SAFETY: dlopen/dlsym with NUL-terminated strings; the address found is
        // cast to the signature declared in the GTK 3 documentation.
        unsafe {
            let lib = libc::dlopen(
                c"libgtk-3.so.0".as_ptr(),
                libc::RTLD_NOW | libc::RTLD_GLOBAL,
            );
            if lib.is_null() {
                return None;
            }
            macro_rules! sym {
                ($name:literal) => {{
                    let p = libc::dlsym(lib, concat!($name, "\0").as_ptr() as *const c_char);
                    if p.is_null() {
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, _>(p)
                }};
            }
            Some(Gtk {
                init_check: sym!("gtk_init_check"),
                offscreen_window_new: sym!("gtk_offscreen_window_new"),
                offscreen_window_get_pixbuf: sym!("gtk_offscreen_window_get_pixbuf"),
                widget_set_size_request: sym!("gtk_widget_set_size_request"),
                widget_set_hexpand: sym!("gtk_widget_set_hexpand"),
                widget_set_vexpand: sym!("gtk_widget_set_vexpand"),
                widget_set_sensitive: sym!("gtk_widget_set_sensitive"),
                widget_get_style_context: sym!("gtk_widget_get_style_context"),
                style_context_add_class: sym!("gtk_style_context_add_class"),
                widget_show_all: sym!("gtk_widget_show_all"),
                widget_queue_draw: sym!("gtk_widget_queue_draw"),
                container_add: sym!("gtk_container_add"),
                container_set_border_width: sym!("gtk_container_set_border_width"),
                box_new: sym!("gtk_box_new"),
                box_pack_start: sym!("gtk_box_pack_start"),
                grid_new: sym!("gtk_grid_new"),
                grid_attach: sym!("gtk_grid_attach"),
                grid_set_row_spacing: sym!("gtk_grid_set_row_spacing"),
                grid_set_column_spacing: sym!("gtk_grid_set_column_spacing"),
                grid_set_column_homogeneous: sym!("gtk_grid_set_column_homogeneous"),
                notebook_new: sym!("gtk_notebook_new"),
                notebook_append_page: sym!("gtk_notebook_append_page"),
                label_new: sym!("gtk_label_new"),
                button_new_with_label: sym!("gtk_button_new_with_label"),
                check_button_new_with_label: sym!("gtk_check_button_new_with_label"),
                radio_button_new_with_label: sym!("gtk_radio_button_new_with_label"),
                toggle_button_set_active: sym!("gtk_toggle_button_set_active"),
                combo_box_text_new: sym!("gtk_combo_box_text_new"),
                combo_box_text_append_text: sym!("gtk_combo_box_text_append_text"),
                combo_box_set_active: sym!("gtk_combo_box_set_active"),
                entry_new: sym!("gtk_entry_new"),
                entry_set_text: sym!("gtk_entry_set_text"),
                spin_button_new_with_range: sym!("gtk_spin_button_new_with_range"),
                spin_button_set_value: sym!("gtk_spin_button_set_value"),
                scale_new_with_range: sym!("gtk_scale_new_with_range"),
                scale_set_draw_value: sym!("gtk_scale_set_draw_value"),
                range_set_value: sym!("gtk_range_set_value"),
                progress_bar_new: sym!("gtk_progress_bar_new"),
                progress_bar_set_fraction: sym!("gtk_progress_bar_set_fraction"),
                switch_new: sym!("gtk_switch_new"),
                switch_set_active: sym!("gtk_switch_set_active"),
                adjustment_new: sym!("gtk_adjustment_new"),
                scrollbar_new: sym!("gtk_scrollbar_new"),
                events_pending: sym!("gtk_events_pending"),
                main_iteration_do: sym!("gtk_main_iteration_do"),
                pixbuf_get_width: sym!("gdk_pixbuf_get_width"),
                pixbuf_get_height: sym!("gdk_pixbuf_get_height"),
                pixbuf_new: sym!("gdk_pixbuf_new"),
                pixbuf_fill: sym!("gdk_pixbuf_fill"),
                pixbuf_scale: sym!("gdk_pixbuf_scale"),
                pixbuf_savev: sym!("gdk_pixbuf_savev"),
                object_unref: sym!("g_object_unref"),
                widget_get_allocated_width: sym!("gtk_widget_get_allocated_width"),
                widget_get_allocated_height: sym!("gtk_widget_get_allocated_height"),
                widget_draw: sym!("gtk_widget_draw"),
                pixbuf_get_from_surface: sym!("gdk_pixbuf_get_from_surface"),
                // cairo is a GTK dependency: dlsym on its handle looks there too.
                cairo_image_surface_create: sym!("cairo_image_surface_create"),
                cairo_create: sym!("cairo_create"),
                cairo_scale: sym!("cairo_scale"),
                cairo_destroy: sym!("cairo_destroy"),
                cairo_surface_destroy: sym!("cairo_surface_destroy"),
                widget_set_state_flags: sym!("gtk_widget_set_state_flags"),
                widget_set_halign: sym!("gtk_widget_set_halign"),
                widget_set_valign: sym!("gtk_widget_set_valign"),
                widget_set_margin_start: sym!("gtk_widget_set_margin_start"),
                label_set_xalign: sym!("gtk_label_set_xalign"),
                label_set_max_width_chars: sym!("gtk_label_set_max_width_chars"),
                label_set_ellipsize: sym!("gtk_label_set_ellipsize"),
                image_new_from_surface: sym!("gtk_image_new_from_surface"),
                pixbuf_new_from_file_at_size: sym!("gdk_pixbuf_new_from_file_at_size"),
                cairo_surface_create_from_pixbuf: sym!("gdk_cairo_surface_create_from_pixbuf"),
                button_new_from_icon_name: sym!("gtk_button_new_from_icon_name"),
                separator_new: sym!("gtk_separator_new"),
                list_box_new: sym!("gtk_list_box_new"),
                list_box_insert: sym!("gtk_list_box_insert"),
                list_box_get_row_at_index: sym!("gtk_list_box_get_row_at_index"),
                list_box_select_row: sym!("gtk_list_box_select_row"),
                flow_box_new: sym!("gtk_flow_box_new"),
                flow_box_insert: sym!("gtk_flow_box_insert"),
                flow_box_get_child_at_index: sym!("gtk_flow_box_get_child_at_index"),
                flow_box_select_child: sym!("gtk_flow_box_select_child"),
                flow_box_set_min_children_per_line: sym!("gtk_flow_box_set_min_children_per_line"),
                flow_box_set_max_children_per_line: sym!("gtk_flow_box_set_max_children_per_line"),
                flow_box_set_homogeneous: sym!("gtk_flow_box_set_homogeneous"),
                flow_box_set_row_spacing: sym!("gtk_flow_box_set_row_spacing"),
                flow_box_set_column_spacing: sym!("gtk_flow_box_set_column_spacing"),
            })
        }
    }

    /// Draw window `window` `zoom` times larger (`gtk_widget_draw` into a cairo
    /// surface with scaling) and return it as a picture; on failure — null.
    unsafe fn draw_zoomed(&self, window: W, zoom: c_int) -> W {
        let (w, h) = (
            (self.widget_get_allocated_width)(window),
            (self.widget_get_allocated_height)(window),
        );
        if w <= 0 || h <= 0 {
            return std::ptr::null_mut();
        }
        let surface = (self.cairo_image_surface_create)(CAIRO_FORMAT_ARGB32, w * zoom, h * zoom);
        if surface.is_null() {
            return std::ptr::null_mut();
        }
        let cr = (self.cairo_create)(surface);
        (self.cairo_scale)(cr, zoom as f64, zoom as f64);
        (self.widget_draw)(window, cr);
        (self.cairo_destroy)(cr);
        let pixbuf = (self.pixbuf_get_from_surface)(surface, 0, 0, w * zoom, h * zoom);
        (self.cairo_surface_destroy)(surface);
        pixbuf
    }

    /// Spin the GTK event queue until it is empty (no more than `limit` steps:
    /// a theme with an endless animation never empties the queue).
    unsafe fn settle(&self, limit: usize) {
        for _ in 0..limit {
            if (self.events_pending)() == 0 {
                break;
            }
            (self.main_iteration_do)(0);
        }
    }
}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

/// `GTK_STATE_FLAG_BACKDROP`: the window is not focused.
const STATE_BACKDROP: c_int = 1 << 6;
/// `GTK_ALIGN_CENTER`.
const ALIGN_CENTER: c_int = 3;
/// `GTK_ICON_SIZE_SMALL_TOOLBAR`.
const ICON_SMALL_TOOLBAR: c_int = 2;
/// `PANGO_ELLIPSIZE_END`.
const ELLIPSIZE_END: c_int = 3;

/// Capture the form(s) and write the PNG(s); the helper's exit code.
pub fn shot(args: &HelperArgs) -> i32 {
    let Some(g) = Gtk::load() else { return NO_GTK };
    // SAFETY: GTK calls from one (the main) thread in the order GTK 3
    // requires: init → widgets → show → frame.
    unsafe {
        if (g.init_check)(std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
            return NO_GTK;
        }
        if args.pieces.is_empty() {
            let window = dialog_form(&g, args, args.form);
            return save(&g, window, args.form, args.size, &args.out);
        }
        // Pieces of a desktop picture: each in its own window; the run is good when
        // at least one was written (the core checks every file).
        let mut any = false;
        for piece in &args.pieces {
            let zoom = rexon_core::widget_shot::render_scale(piece.form_size, piece.size);
            let window = if piece.form == rexon_core::widget_shot::PIECE_FILES {
                files_form(&g, args, piece.form_size, zoom)
            } else {
                let w = dialog_form(&g, args, piece.form_size);
                // The dialog stands behind the active window: its unfocused look.
                (g.widget_set_state_flags)(w, STATE_BACKDROP, 0);
                w
            };
            any |= save(&g, window, piece.form_size, piece.size, &piece.out) == 0;
        }
        if any {
            0
        } else {
            SAVE_FAILED
        }
    }
}

/// The widget form of the tile shot (the dialog window of a desktop picture):
/// tabs, buttons, check and radio buttons, a list, a field, a spin box, a
/// slider, a progress bar, a switch and a scroll bar.
unsafe fn dialog_form(g: &Gtk, args: &HelperArgs, form: (i32, i32)) -> W {
    let t = |i: usize| c(args.texts.get(i).map(String::as_str).unwrap_or(""));
    let window = (g.offscreen_window_new)();
    (g.widget_set_size_request)(window, form.0, form.1);

    let outer = (g.box_new)(HORIZONTAL, 6);
    (g.container_set_border_width)(outer, 6);
    (g.container_add)(window, outer);

    let notebook = (g.notebook_new)();
    (g.widget_set_hexpand)(notebook, 1);
    (g.box_pack_start)(outer, notebook, 1, 1, 0);

    let grid = (g.grid_new)();
    (g.container_set_border_width)(grid, 8);
    (g.grid_set_row_spacing)(grid, 6);
    (g.grid_set_column_spacing)(grid, 8);
    (g.grid_set_column_homogeneous)(grid, 1);
    (g.notebook_append_page)(notebook, grid, (g.label_new)(t(0).as_ptr()));
    (g.notebook_append_page)(
        notebook,
        (g.box_new)(VERTICAL, 0),
        (g.label_new)(t(1).as_ptr()),
    );

    let apply = (g.button_new_with_label)(t(2).as_ptr());
    (g.style_context_add_class)(
        (g.widget_get_style_context)(apply),
        c"suggested-action".as_ptr(),
    );
    let combo = (g.combo_box_text_new)();
    (g.combo_box_text_append_text)(combo, t(6).as_ptr());
    (g.combo_box_set_active)(combo, 0);
    let check = (g.check_button_new_with_label)(t(4).as_ptr());
    (g.toggle_button_set_active)(check, 1);
    let radio = (g.radio_button_new_with_label)(std::ptr::null_mut(), t(5).as_ptr());
    (g.toggle_button_set_active)(radio, 1);
    let entry = (g.entry_new)();
    (g.entry_set_text)(entry, t(7).as_ptr());
    let spin = (g.spin_button_new_with_range)(0.0, 100.0, 1.0);
    (g.spin_button_set_value)(spin, 42.0);
    let scale = (g.scale_new_with_range)(HORIZONTAL, 0.0, 100.0, 1.0);
    (g.scale_set_draw_value)(scale, 0);
    (g.range_set_value)(scale, 60.0);
    let progress = (g.progress_bar_new)();
    (g.progress_bar_set_fraction)(progress, 0.6);
    let cancel = (g.button_new_with_label)(t(3).as_ptr());
    (g.widget_set_sensitive)(cancel, 0);
    let switch = (g.switch_new)();
    (g.switch_set_active)(switch, 1);
    let switch_row = (g.box_new)(HORIZONTAL, 0);
    (g.box_pack_start)(switch_row, switch, 0, 0, 0);

    let cells: [(W, c_int, c_int); 10] = [
        (apply, 0, 0),
        (combo, 1, 0),
        (check, 0, 1),
        (radio, 1, 1),
        (entry, 0, 2),
        (spin, 1, 2),
        (scale, 0, 3),
        (progress, 1, 3),
        (cancel, 0, 4),
        (switch_row, 1, 4),
    ];
    for (w, col, row) in cells {
        (g.grid_attach)(grid, w, col, row, 1, 1);
    }
    (g.widget_set_vexpand)(progress, 0);

    let adj = (g.adjustment_new)(20.0, 0.0, 100.0, 1.0, 10.0, 40.0);
    let scrollbar = (g.scrollbar_new)(VERTICAL, adj);
    (g.box_pack_start)(outer, scrollbar, 0, 0, 0);
    window
}

/// An icon picture of `role` from its file at `size` logical points, drawn
/// `zoom` times sharper (the window is drawn `zoom` times larger); a missing
/// icon — an empty box of the same size, so the layout does not move.
unsafe fn icon(g: &Gtk, args: &HelperArgs, role: &str, size: c_int, zoom: c_int) -> W {
    let path = args
        .icons
        .iter()
        .find(|(r, _)| r == role)
        .map(|(_, p)| c(p));
    let image = path.and_then(|p| {
        let mut err: W = std::ptr::null_mut();
        let pixbuf =
            (g.pixbuf_new_from_file_at_size)(p.as_ptr(), size * zoom, size * zoom, &mut err);
        if pixbuf.is_null() {
            return None;
        }
        let surface = (g.cairo_surface_create_from_pixbuf)(pixbuf, zoom, std::ptr::null_mut());
        (g.object_unref)(pixbuf);
        if surface.is_null() {
            return None;
        }
        let image = (g.image_new_from_surface)(surface);
        (g.cairo_surface_destroy)(surface);
        Some(image)
    });
    image.unwrap_or_else(|| {
        let b = (g.box_new)(HORIZONTAL, 0);
        (g.widget_set_size_request)(b, size, size);
        b
    })
}

/// The file manager window contents: a tool bar (back, forward, the location,
/// search), the places on the left with the home folder selected, the folders of
/// the home directory as icons with one selected, a status line.
unsafe fn files_form(g: &Gtk, args: &HelperArgs, form: (i32, i32), zoom: c_int) -> W {
    let label = |i: usize| c(args.labels.get(i).map(String::as_str).unwrap_or(""));
    let class = |w: W, name: &std::ffi::CStr| {
        (g.style_context_add_class)((g.widget_get_style_context)(w), name.as_ptr())
    };
    let window = (g.offscreen_window_new)();
    (g.widget_set_size_request)(window, form.0, form.1);
    let column = (g.box_new)(VERTICAL, 0);
    (g.container_add)(window, column);

    // The tool bar.
    let bar = (g.box_new)(HORIZONTAL, 6);
    class(bar, c"toolbar");
    class(bar, c"primary-toolbar");
    (g.container_set_border_width)(bar, 6);
    let nav = (g.box_new)(HORIZONTAL, 0);
    class(nav, c"linked");
    for name in [c"go-previous-symbolic", c"go-next-symbolic"] {
        let b = (g.button_new_from_icon_name)(name.as_ptr(), ICON_SMALL_TOOLBAR);
        (g.box_pack_start)(nav, b, 0, 0, 0);
    }
    (g.box_pack_start)(bar, nav, 0, 0, 0);
    let location = (g.entry_new)();
    let home = label(0);
    (g.entry_set_text)(location, home.as_ptr());
    (g.widget_set_hexpand)(location, 1);
    (g.box_pack_start)(bar, location, 1, 1, 0);
    for name in [c"edit-find-symbolic", c"view-grid-symbolic"] {
        let b = (g.button_new_from_icon_name)(name.as_ptr(), ICON_SMALL_TOOLBAR);
        (g.box_pack_start)(bar, b, 0, 0, 0);
    }
    (g.box_pack_start)(column, bar, 0, 0, 0);
    (g.box_pack_start)(column, (g.separator_new)(HORIZONTAL), 0, 0, 0);

    let body = (g.box_new)(HORIZONTAL, 0);
    (g.widget_set_vexpand)(body, 1);
    (g.box_pack_start)(column, body, 1, 1, 0);

    // The places: icon and name rows, the home folder selected.
    let side = (g.list_box_new)();
    class(side, c"sidebar");
    class(side, c"navigation-sidebar");
    (g.widget_set_size_request)(side, 160, -1);
    let places: [(&str, usize); 6] = [
        ("side-home", 0),
        ("side-desktop", 1),
        ("side-documents", 2),
        ("side-downloads", 3),
        ("side-pictures", 5),
        ("side-trash", 9),
    ];
    for (i, (role, text)) in places.iter().enumerate() {
        let row = (g.box_new)(HORIZONTAL, 8);
        (g.container_set_border_width)(row, 5);
        (g.widget_set_margin_start)(row, 6);
        (g.box_pack_start)(row, icon(g, args, role, 16, zoom), 0, 0, 0);
        let name = label(*text);
        let l = (g.label_new)(name.as_ptr());
        (g.label_set_xalign)(l, 0.0);
        (g.box_pack_start)(row, l, 1, 1, 0);
        (g.list_box_insert)(side, row, i as c_int);
    }
    let first = (g.list_box_get_row_at_index)(side, 0);
    if !first.is_null() {
        (g.list_box_select_row)(side, first);
    }
    (g.box_pack_start)(body, side, 0, 0, 0);
    (g.box_pack_start)(body, (g.separator_new)(VERTICAL), 0, 0, 0);

    // The folders.
    let view = (g.flow_box_new)();
    class(view, c"view");
    (g.container_set_border_width)(view, 10);
    (g.flow_box_set_homogeneous)(view, 1);
    (g.flow_box_set_min_children_per_line)(view, 4);
    (g.flow_box_set_max_children_per_line)(view, 8);
    (g.flow_box_set_row_spacing)(view, 6);
    (g.flow_box_set_column_spacing)(view, 6);
    (g.widget_set_valign)(view, 1);
    let folders: [(&str, usize); 8] = [
        ("desktop", 1),
        ("documents", 2),
        ("downloads", 3),
        ("music", 4),
        ("pictures", 5),
        ("videos", 6),
        ("templates", 7),
        ("public", 8),
    ];
    for (i, (role, text)) in folders.iter().enumerate() {
        let cell = (g.box_new)(VERTICAL, 4);
        (g.container_set_border_width)(cell, 4);
        let image = icon(g, args, role, 48, zoom);
        (g.widget_set_halign)(image, ALIGN_CENTER);
        (g.box_pack_start)(cell, image, 0, 0, 0);
        let name = label(*text);
        let l = (g.label_new)(name.as_ptr());
        (g.label_set_max_width_chars)(l, 11);
        (g.label_set_ellipsize)(l, ELLIPSIZE_END);
        (g.box_pack_start)(cell, l, 0, 0, 0);
        (g.flow_box_insert)(view, cell, i as c_int);
    }
    let picked = (g.flow_box_get_child_at_index)(view, 4);
    if !picked.is_null() {
        (g.flow_box_select_child)(view, picked);
    }
    // The view background fills the whole right side, as in a file manager.
    let pane = (g.box_new)(VERTICAL, 0);
    class(pane, c"view");
    (g.widget_set_hexpand)(pane, 1);
    (g.box_pack_start)(pane, view, 0, 0, 0);
    (g.box_pack_start)(body, pane, 1, 1, 0);
    window
}

/// Show window `window` of logical size `form`, draw it `size`-fit and write the
/// PNG `out`; the exit code of this frame.
unsafe fn save(g: &Gtk, window: W, form: (i32, i32), size: (i32, i32), out: &str) -> i32 {
    (g.widget_show_all)(window);
    g.settle(500);
    (g.widget_queue_draw)(window);
    g.settle(500);

    // The form is drawn larger and then only shrunk: a stretched frame came
    // out blurry. If drawing larger failed — the window's own picture.
    let zoom = rexon_core::widget_shot::render_scale(form, size);
    let mut shot = if zoom > 1 {
        g.draw_zoomed(window, zoom)
    } else {
        std::ptr::null_mut()
    };
    if shot.is_null() {
        shot = (g.offscreen_window_get_pixbuf)(window);
    }
    if shot.is_null() {
        return SAVE_FAILED;
    }
    let (sw, sh) = ((g.pixbuf_get_width)(shot), (g.pixbuf_get_height)(shot));
    let (ow, oh) = size;
    if sw <= 0 || sh <= 0 {
        (g.object_unref)(shot);
        return SAVE_FAILED;
    }
    // Fit with the aspect ratio preserved into a transparent frame.
    let k = (ow as f64 / sw as f64).min(oh as f64 / sh as f64);
    let (dw, dh) = (
        ((sw as f64 * k).round() as c_int).max(1),
        ((sh as f64 * k).round() as c_int).max(1),
    );
    let (dx, dy) = ((ow - dw) / 2, (oh - dh) / 2);
    let frame = (g.pixbuf_new)(0, 1, 8, ow, oh);
    if frame.is_null() {
        (g.object_unref)(shot);
        return SAVE_FAILED;
    }
    (g.pixbuf_fill)(frame, 0);
    (g.pixbuf_scale)(
        shot,
        frame,
        dx,
        dy,
        dw,
        dh,
        dx as f64,
        dy as f64,
        k,
        k,
        INTERP_HYPER,
    );
    let out = c(out);
    let mut err: *mut c_void = std::ptr::null_mut();
    let saved = (g.pixbuf_savev)(
        frame,
        out.as_ptr(),
        c"png".as_ptr(),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        &mut err,
    );
    (g.object_unref)(shot);
    (g.object_unref)(frame);
    if saved == 0 {
        if !err.is_null() {
            // GError: { domain: u32, code: i32, message: *char }.
            let msg = *(err as *const u8).add(8).cast::<*const c_char>();
            if !msg.is_null() {
                eprintln!(
                    "rexon-theme-shot: {}",
                    CStr::from_ptr(msg).to_string_lossy()
                );
            }
        }
        return SAVE_FAILED;
    }
    0
}
