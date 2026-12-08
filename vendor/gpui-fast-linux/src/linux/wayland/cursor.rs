use crate::linux::Globals;
use crate::linux::{DEFAULT_CURSOR_ICON_NAME, log_cursor_icon_warning};
use anyhow::{Context as _, anyhow};
use gpui_util::ResultExt;

use collections::HashMap;
use gpui::{CursorBitmap, CustomCursor, CustomCursorId};
use std::io::Write as _;
use std::os::fd::{AsFd as _, FromRawFd as _};

use super::client::WaylandClientStatePtr;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::protocol::{wl_pointer::WlPointer, wl_shm, wl_shm::WlShm};
use wayland_client::{Connection, QueueHandle};
use wayland_cursor::{CursorImageBuffer, CursorTheme};

/// Custom cursor buffers kept per image and raster width; beyond this the cache is cleared.
const MAX_CUSTOM_BUFFERS: usize = 32;

pub(crate) struct Cursor {
    loaded_theme: Option<LoadedTheme>,
    size: u32,
    scaled_size: u32,
    surface: WlSurface,
    shm: WlShm,
    connection: Connection,
    qh: QueueHandle<WaylandClientStatePtr>,
    /// `wl_shm` buffers for custom cursor images, by image and raster width (one per scale).
    custom_buffers: HashMap<(CustomCursorId, u32), WlBuffer>,
    /// The custom buffer attached to the cursor surface now, never evicted.
    attached_custom: Option<(CustomCursorId, u32)>,
}

pub(crate) struct LoadedTheme {
    theme: CursorTheme,
    name: Option<String>,
    scaled_size: u32,
}

impl Drop for Cursor {
    fn drop(&mut self) {
        self.loaded_theme.take();
        for (_, buffer) in self.custom_buffers.drain() {
            buffer.destroy();
        }
        self.surface.destroy();
    }
}

impl Cursor {
    pub fn new(connection: &Connection, globals: &Globals, size: u32) -> Self {
        let mut this = Self {
            loaded_theme: None,
            size,
            scaled_size: size,
            surface: globals.compositor.create_surface(&globals.qh, ()),
            shm: globals.shm.clone(),
            connection: connection.clone(),
            qh: globals.qh.clone(),
            custom_buffers: HashMap::default(),
            attached_custom: None,
        };
        this.set_theme_internal(None);
        this
    }

    fn set_theme_internal(&mut self, theme_name: Option<String>) {
        if let Some(loaded_theme) = self.loaded_theme.as_ref()
            && loaded_theme.name == theme_name
            && loaded_theme.scaled_size == self.scaled_size
        {
            return;
        }
        let result = if let Some(theme_name) = theme_name.as_ref() {
            CursorTheme::load_from_name(
                &self.connection,
                self.shm.clone(),
                theme_name,
                self.scaled_size,
            )
        } else {
            CursorTheme::load(&self.connection, self.shm.clone(), self.scaled_size)
        };
        if let Some(theme) = result
            .context("Wayland: Failed to load cursor theme")
            .log_err()
        {
            self.loaded_theme = Some(LoadedTheme {
                theme,
                name: theme_name,
                scaled_size: self.scaled_size,
            });
        }
    }

    pub fn set_theme(&mut self, theme_name: String) {
        self.set_theme_internal(Some(theme_name));
    }

    fn set_scaled_size(&mut self, scaled_size: u32) {
        self.scaled_size = scaled_size;
        let theme_name = self
            .loaded_theme
            .as_ref()
            .and_then(|loaded_theme| loaded_theme.name.clone());
        self.set_theme_internal(theme_name);
    }

    pub fn set_size(&mut self, size: u32) {
        self.size = size;
        self.set_scaled_size(size);
    }

    pub fn set_icon(
        &mut self,
        wl_pointer: &WlPointer,
        serial_id: u32,
        cursor_icon_names: &[&str],
        scale: i32,
    ) {
        self.set_scaled_size(self.size * scale as u32);

        let Some(loaded_theme) = &mut self.loaded_theme else {
            log::warn!("Wayland: Unable to load cursor themes");
            return;
        };
        let theme = &mut loaded_theme.theme;

        let buffer: &CursorImageBuffer;
        'outer: {
            for cursor_icon_name in cursor_icon_names {
                if let Some(cursor) = theme.get_cursor(cursor_icon_name) {
                    buffer = &cursor[0];
                    break 'outer;
                }
            }

            if let Some(cursor) = theme.get_cursor(DEFAULT_CURSOR_ICON_NAME) {
                buffer = &cursor[0];
                log_cursor_icon_warning(anyhow!(
                    "wayland: Unable to get cursor icon {:?}. \
                    Using default cursor icon: '{}'",
                    cursor_icon_names,
                    DEFAULT_CURSOR_ICON_NAME
                ));
            } else {
                log_cursor_icon_warning(anyhow!(
                    "wayland: Unable to fallback on default cursor icon '{}' for theme '{}'",
                    DEFAULT_CURSOR_ICON_NAME,
                    loaded_theme.name.as_deref().unwrap_or("default")
                ));
                return;
            }
        }

        let (width, height) = buffer.dimensions();
        let (hot_x, hot_y) = buffer.hotspot();

        self.surface.set_buffer_scale(scale);

        wl_pointer.set_cursor(
            serial_id,
            Some(&self.surface),
            hot_x as i32 / scale,
            hot_y as i32 / scale,
        );

        self.surface.attach(Some(buffer), 0, 0);
        self.surface.damage(0, 0, width as i32, height as i32);
        self.surface.commit();
        self.attached_custom = None;
    }

    /// Shows `cursor`'s image on the cursor surface at the integer buffer `scale`, returning
    /// whether it did. Wayland buffer scales are whole numbers, so a fractional window scale
    /// uses the output's integer scale; a raster whose size the scale does not divide (a
    /// protocol error) is refused and the caller falls back to a standard cursor.
    pub fn set_custom(
        &mut self,
        wl_pointer: &WlPointer,
        serial_id: u32,
        cursor: &CustomCursor,
        scale: i32,
    ) -> bool {
        let scale = scale.max(1);
        let Some(bitmap) = cursor.bitmap(scale as f32) else {
            return false;
        };
        let whole = scale as u32;
        if bitmap.width % whole != 0 || bitmap.height % whole != 0 {
            return false;
        }
        let key = (cursor.id(), bitmap.width);
        if !self.custom_buffers.contains_key(&key) {
            let Some(buffer) = self
                .create_buffer(&bitmap)
                .context("Wayland: failed to create a custom cursor buffer")
                .log_err()
            else {
                return false;
            };
            let attached = self.attached_custom;
            let evicted = gpui::evict_cursor_cache(
                &mut self.custom_buffers,
                MAX_CUSTOM_BUFFERS,
                |key, _| Some(*key) == attached,
            );
            for buffer in evicted {
                buffer.destroy();
            }
            self.custom_buffers.insert(key, buffer);
        }
        let Some(buffer) = self.custom_buffers.get(&key) else {
            return false;
        };
        let (hot_x, hot_y) = bitmap.hotspot;
        self.surface.set_buffer_scale(scale);
        wl_pointer.set_cursor(
            serial_id,
            Some(&self.surface),
            (hot_x / whole) as i32,
            (hot_y / whole) as i32,
        );
        self.surface.attach(Some(buffer), 0, 0);
        self.surface
            .damage(0, 0, bitmap.width as i32, bitmap.height as i32);
        self.surface.commit();
        self.attached_custom = Some(key);
        true
    }

    /// One `Argb8888` buffer holding `bitmap`, in its own memfd-backed pool. The pool is
    /// destroyed at once (the buffer keeps the memory) and the fd closed (the compositor holds
    /// its own).
    fn create_buffer(&self, bitmap: &CursorBitmap) -> anyhow::Result<WlBuffer> {
        let len = i32::try_from(bitmap.pixels.len())?;
        // SAFETY: a valid NUL-terminated name and flags; the result is checked below.
        let fd = unsafe { libc::memfd_create(c"gpui-cursor".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: `fd` is a freshly created descriptor this function owns.
        let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
        file.write_all(&bitmap.pixels)?;
        let pool = self.shm.create_pool(file.as_fd(), len, &self.qh, ());
        let buffer = pool.create_buffer(
            0,
            i32::try_from(bitmap.width)?,
            i32::try_from(bitmap.height)?,
            i32::try_from(bitmap.width * 4)?,
            wl_shm::Format::Argb8888,
            &self.qh,
            (),
        );
        pool.destroy();
        Ok(buffer)
    }
}
