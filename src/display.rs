use anyhow::{Context, Result};
use fontdue::{Font, FontSettings};
use std::fs::{File, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::ptr;

pub const KOBO_DEFAULT_WIDTH: usize = 1404;
pub const KOBO_DEFAULT_HEIGHT: usize = 1872;

// HWTCON ioctl constants from NiLuJe/FBInk/eink/mtk-kobo.h
const HWTCON_SEND_UPDATE: u32 = 0x4024_462E; // _IOW('F', 0x2E, struct hwtcon_update_data)
const HWTCON_WAVEFORM_MODE_DU: u32 = 1;
const HWTCON_WAVEFORM_MODE_GC16: u32 = 2;
const UPDATE_MODE_PARTIAL: u32 = 0;
const UPDATE_MODE_FULL: u32 = 1;

const FBIOGET_VSCREENINFO: u32 = 0x4600;
const FBIOGET_FSCREENINFO: u32 = 0x4602;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshMode {
    /// Fast monochrome partial update (DU) — ideal for typing & button presses.
    Fast,
    /// High-quality 16-level grayscale partial update (GC16) — ideal for new chat messages.
    Quality,
    /// Full flashing screen refresh (GC16 FULL) — clears E-Ink ghosting.
    Full,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct HwtconRect {
    top: u32,
    left: u32,
    width: u32,
    height: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct HwtconUpdateData {
    update_region: HwtconRect,
    waveform_mode: u32,
    update_mode: u32,
    update_marker: u32,
    flags: u32,
    dither_mode: i32,
}

#[repr(C)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

#[repr(C)]
struct FbVarScreeninfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pixclock: u32,
    left_margin: u32,
    right_margin: u32,
    upper_margin: u32,
    lower_margin: u32,
    hsync_len: u32,
    vsync_len: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

#[repr(C)]
struct FbFixScreeninfo {
    id: [u8; 16],
    smem_start: libc::c_ulong,
    smem_len: u32,
    type_: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: libc::c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

pub struct Fonts {
    pub regular: Font,
    pub bold: Font,
}

impl Fonts {
    pub fn load_embedded() -> Result<Self> {
        let regular_bytes = include_bytes!("../assets/fonts/DejaVuSans.ttf");
        let bold_bytes = include_bytes!("../assets/fonts/DejaVuSans-Bold.ttf");
        let regular = Font::from_bytes(regular_bytes as &[u8], FontSettings::default())
            .map_err(|e| anyhow::anyhow!("Failed to load regular font: {}", e))?;
        let bold = Font::from_bytes(bold_bytes as &[u8], FontSettings::default())
            .map_err(|e| anyhow::anyhow!("Failed to load bold font: {}", e))?;
        Ok(Self { regular, bold })
    }
}

/// 8-bit grayscale offscreen canvas (255 = white, 0 = black).
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![255; width * height],
        }
    }

    pub fn clear(&mut self, gray: u8) {
        self.pixels.fill(gray);
    }

    #[inline]
    pub fn set_pixel(&mut self, x: i32, y: i32, gray: u8) {
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
            self.pixels[y as usize * self.width + x as usize] = gray;
        }
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, gray: u8, alpha: u8) {
        if alpha == 0 {
            return;
        }
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
            let idx = y as usize * self.width + x as usize;
            if alpha == 255 {
                self.pixels[idx] = gray;
            } else {
                let dst = self.pixels[idx] as u32;
                let src = gray as u32;
                let a = alpha as u32;
                self.pixels[idx] = ((src * a + dst * (255 - a)) / 255) as u8;
            }
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, gray: u8) {
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = (x + w).min(self.width as i32).max(0) as usize;
        let y1 = (y + h).min(self.height as i32).max(0) as usize;
        for row in y0..y1 {
            let start = row * self.width + x0;
            let end = row * self.width + x1;
            self.pixels[start..end].fill(gray);
        }
    }

    pub fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, thickness: i32, gray: u8) {
        self.fill_rect(x, y, w, thickness, gray);
        self.fill_rect(x, y + h - thickness, w, thickness, gray);
        self.fill_rect(x, y, thickness, h, gray);
        self.fill_rect(x + w - thickness, y, thickness, h, gray);
    }

    pub fn draw_rounded_box(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        fill_gray: u8,
        border_gray: Option<(i32, u8)>,
    ) {
        self.draw_rounded_box_clipped(
            x,
            y,
            w,
            h,
            radius,
            fill_gray,
            border_gray,
            0,
            self.height as i32,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_rounded_box_clipped(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        fill_gray: u8,
        border_gray: Option<(i32, u8)>,
        clip_y0: i32,
        clip_y1: i32,
    ) {
        let r = radius.min(w / 2).min(h / 2).max(0);
        // Simple fast rounded rectangle using corner distance check
        let x0 = x.max(0);
        let y0 = y.max(0).max(clip_y0);
        let x1 = (x + w).min(self.width as i32);
        let y1 = (y + h).min(self.height as i32).min(clip_y1);

        let (border_t, border_c) = border_gray.unwrap_or((0, 0));

        for py in y0..y1 {
            for px in x0..x1 {
                let lx = px - x;
                let ly = py - y;

                // Check distance from inner corner centers if inside corner regions
                let cx = if lx < r {
                    r - lx
                } else if lx >= w - r {
                    lx - (w - 1 - r)
                } else {
                    0
                };
                let cy = if ly < r {
                    r - ly
                } else if ly >= h - r {
                    ly - (h - 1 - r)
                } else {
                    0
                };

                if cx > 0 && cy > 0 && (cx * cx + cy * cy > r * r) {
                    continue;
                }

                let is_border = border_t > 0
                    && (lx < border_t
                        || lx >= w - border_t
                        || ly < border_t
                        || ly >= h - border_t
                        || (cx > 0
                            && cy > 0
                            && (cx * cx + cy * cy > (r - border_t).max(0) * (r - border_t).max(0))));

                self.set_pixel(px, py, if is_border { border_c } else { fill_gray });
            }
        }
    }

    pub fn measure_text(&self, font: &Font, size: f32, text: &str) -> i32 {
        let mut width = 0.0f32;
        for ch in text.chars() {
            let (metrics, _) = font.rasterize(ch, size);
            width += metrics.advance_width;
        }
        width.ceil() as i32
    }

    /// Draws single-line text where `baseline_y` is the text baseline. Returns advance width.
    pub fn draw_text(&mut self, font: &Font, size: f32, x: i32, baseline_y: i32, text: &str, gray: u8) -> i32 {
        let mut cursor_x = x as f32;
        for ch in text.chars() {
            let (metrics, bitmap) = font.rasterize(ch, size);
            let gx = cursor_x.round() as i32 + metrics.xmin;
            let gy = baseline_y - metrics.height as i32 - metrics.ymin;

            for row in 0..metrics.height {
                for col in 0..metrics.width {
                    let alpha = bitmap[row * metrics.width + col];
                    self.blend_pixel(gx + col as i32, gy + row as i32, gray, alpha);
                }
            }
            cursor_x += metrics.advance_width;
        }
        (cursor_x - x as f32).round() as i32
    }

    /// Wraps text into lines that fit within `max_width` pixels.
    pub fn wrap_text(&self, font: &Font, size: f32, text: &str, max_width: i32) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            if paragraph.is_empty() {
                lines.push(String::new());
                continue;
            }
            let mut current = String::new();
            for word in paragraph.split_whitespace() {
                let candidate = if current.is_empty() {
                    word.to_string()
                } else {
                    format!("{} {}", current, word)
                };
                if self.measure_text(font, size, &candidate) <= max_width {
                    current = candidate;
                } else {
                    if !current.is_empty() {
                        lines.push(current);
                        current = String::new();
                    }
                    // If a single word is wider than max_width, break by character
                    if self.measure_text(font, size, word) > max_width {
                        let mut chunk = String::new();
                        for ch in word.chars() {
                            let mut next = chunk.clone();
                            next.push(ch);
                            if self.measure_text(font, size, &next) > max_width && !chunk.is_empty() {
                                lines.push(chunk);
                                chunk = ch.to_string();
                            } else {
                                chunk = next;
                            }
                        }
                        current = chunk;
                    } else {
                        current = word.to_string();
                    }
                }
            }
            if !current.is_empty() {
                lines.push(current);
            }
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }

    /// Saves the canvas to a binary PGM (`P5`) file for desktop previewing.
    pub fn save_pgm(&self, path: &str) -> Result<()> {
        use std::io::Write;
        let mut f = File::create(path)?;
        write!(f, "P5\n{} {}\n255\n", self.width, self.height)?;
        f.write_all(&self.pixels)?;
        Ok(())
    }
}

pub struct KoboFramebuffer {
    file: File,
    mmap_ptr: *mut u8,
    mmap_len: usize,
    pub width: usize,
    pub height: usize,
    bpp: usize,
    line_length: usize,
    marker: u32,
    saved_fb: Vec<u8>,
}

impl KoboFramebuffer {
    pub fn open(path: &str) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| format!("Failed to open framebuffer {}", path))?;
        let fd = file.as_raw_fd();

        let mut vinfo: FbVarScreeninfo = unsafe { std::mem::zeroed() };
        let mut finfo: FbFixScreeninfo = unsafe { std::mem::zeroed() };

        unsafe {
            if libc::ioctl(fd, FBIOGET_VSCREENINFO as _, &mut vinfo) < 0 {
                return Err(anyhow::anyhow!("FBIOGET_VSCREENINFO failed"));
            }
            if libc::ioctl(fd, FBIOGET_FSCREENINFO as _, &mut finfo) < 0 {
                return Err(anyhow::anyhow!("FBIOGET_FSCREENINFO failed"));
            }
        }

        let width = vinfo.xres as usize;
        let height = vinfo.yres as usize;
        let bpp = vinfo.bits_per_pixel as usize;
        let line_length = finfo.line_length as usize;
        let mmap_len = (finfo.smem_len as usize).max(line_length * height);
        eprintln!(
            "Opened {} ({}x{}, {}bpp, line_length={}, rotate={})",
            path, width, height, bpp, line_length, vinfo.rotate
        );

        let mmap_ptr = unsafe {
            libc::mmap(
                ptr::null_mut(),
                mmap_len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if mmap_ptr == libc::MAP_FAILED {
            return Err(anyhow::anyhow!("Failed to mmap framebuffer"));
        }

        let save_len = (line_length * height).min(mmap_len);
        let saved_fb = unsafe { std::slice::from_raw_parts(mmap_ptr as *const u8, save_len).to_vec() };

        Ok(Self {
            file,
            mmap_ptr: mmap_ptr as *mut u8,
            mmap_len,
            width,
            height,
            bpp,
            line_length,
            marker: 1,
            saved_fb,
        })
    }

    /// Restores the original framebuffer contents (e.g. Nickel's UI) and refreshes the screen.
    pub fn restore_saved(&mut self) -> Result<()> {
        if !self.saved_fb.is_empty() {
            unsafe {
                let fb = std::slice::from_raw_parts_mut(self.mmap_ptr, self.mmap_len);
                let len = self.saved_fb.len().min(self.mmap_len);
                fb[..len].copy_from_slice(&self.saved_fb[..len]);
            }
        }
        self.send_update(0, 0, self.width, self.height, RefreshMode::Full)
    }

    fn send_update(&mut self, x0: usize, y0: usize, w: usize, h: usize, mode: RefreshMode) -> Result<()> {
        let (waveform_mode, update_mode) = match mode {
            RefreshMode::Fast => (HWTCON_WAVEFORM_MODE_DU, UPDATE_MODE_PARTIAL),
            RefreshMode::Quality => (HWTCON_WAVEFORM_MODE_GC16, UPDATE_MODE_PARTIAL),
            RefreshMode::Full => (HWTCON_WAVEFORM_MODE_GC16, UPDATE_MODE_FULL),
        };

        self.marker = self.marker.wrapping_add(1).max(1);
        let update = HwtconUpdateData {
            update_region: HwtconRect {
                top: y0 as u32,
                left: x0 as u32,
                width: w as u32,
                height: h as u32,
            },
            waveform_mode,
            update_mode,
            update_marker: self.marker,
            flags: 0,
            dither_mode: 0,
        };

        let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), HWTCON_SEND_UPDATE as _, &update) };
        if rc < 0 {
            return Err(anyhow::anyhow!(
                "HWTCON_SEND_UPDATE failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    /// Blits a rectangular region of `canvas` to `/dev/fb0` and triggers an `hwtcon` E-Ink refresh.
    pub fn flush(&mut self, canvas: &Canvas, x: usize, y: usize, w: usize, h: usize, mode: RefreshMode) -> Result<()> {
        let x0 = x.min(self.width);
        let y0 = y.min(self.height);
        let x1 = (x + w).min(self.width).min(canvas.width);
        let y1 = (y + h).min(self.height).min(canvas.height);

        if x0 >= x1 || y0 >= y1 {
            return Ok(());
        }

        unsafe {
            let fb = std::slice::from_raw_parts_mut(self.mmap_ptr, self.mmap_len);
            match self.bpp {
                32 => {
                    for row in y0..y1 {
                        let dst_row = row * self.line_length;
                        let src_row = row * canvas.width;
                        for col in x0..x1 {
                            let g = canvas.pixels[src_row + col];
                            let off = dst_row + col * 4;
                            fb[off] = g;
                            fb[off + 1] = g;
                            fb[off + 2] = g;
                            fb[off + 3] = 0xFF;
                        }
                    }
                }
                16 => {
                    for row in y0..y1 {
                        let dst_row = row * self.line_length;
                        let src_row = row * canvas.width;
                        for col in x0..x1 {
                            let g = canvas.pixels[src_row + col] as u16;
                            let rgb565 = ((g >> 3) << 11) | ((g >> 2) << 5) | (g >> 3);
                            let off = dst_row + col * 2;
                            fb[off] = (rgb565 & 0xFF) as u8;
                            fb[off + 1] = (rgb565 >> 8) as u8;
                        }
                    }
                }
                8 => {
                    for row in y0..y1 {
                        let dst_row = row * self.line_length;
                        let src_row = row * canvas.width;
                        fb[dst_row + x0..dst_row + x1].copy_from_slice(&canvas.pixels[src_row + x0..src_row + x1]);
                    }
                }
                other => return Err(anyhow::anyhow!("Unsupported framebuffer bpp: {}", other)),
            }
        }

        self.send_update(x0, y0, x1 - x0, y1 - y0, mode)
    }
}

impl Drop for KoboFramebuffer {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.mmap_ptr as *mut libc::c_void, self.mmap_len);
        }
    }
}
