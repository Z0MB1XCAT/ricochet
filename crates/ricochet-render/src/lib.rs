//! Draws a grid of text into a window with Direct3D 11, Direct2D and DirectWrite.

use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::WaitForSingleObject;
pub use windows::core::Result;
use windows::core::{HSTRING, Interface, PCWSTR, w};
use windows_numerics::Vector2;

/// Text layouts kept before starting over.
const MAX_LAYOUTS: usize = 4096;
/// Buffers grow in steps of this many pixels while a window is resized.
const SPARE: u32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

impl Style {
    fn face(self) -> usize {
        usize::from(self.bold) | usize::from(self.italic) << 1
    }
}

/// One cell. Colours are 0xRRGGBB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// A space for empty cells and the second half of wide characters.
    pub c: char,
    /// The whole character when it takes more than one code point.
    pub cluster: Option<Box<str>>,
    pub wide: bool,
    pub fg: u32,
    pub bg: u32,
    pub style: Style,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Hollow,
    Beam,
    Underline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub col: usize,
    pub row: usize,
    pub wide: bool,
    pub shape: CursorShape,
    pub color: u32,
}

/// Something drawn over the grid, such as a tab. Measured in pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Fill {
        rect: Rect,
        radius: f32,
        color: u32,
    },
    /// One line, centred vertically and cut off with an ellipsis.
    Label {
        rect: Rect,
        text: String,
        color: u32,
    },
    /// A symbol in the centre, from the Windows icon font.
    Icon {
        rect: Rect,
        icon: char,
        color: u32,
    },
    /// A few bold characters in the centre.
    Badge {
        rect: Rect,
        text: &'static str,
        color: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

impl From<Rect> for D2D_RECT_F {
    fn from(r: Rect) -> Self {
        Self { left: r.x, top: r.y, right: r.x + r.width, bottom: r.y + r.height }
    }
}

/// Everything on screen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Frame {
    pub cols: usize,
    /// Row by row.
    pub cells: Vec<Cell>,
    pub background: u32,
    pub cursor: Option<Cursor>,
    /// Text being composed in an input method, drawn at the cursor.
    pub preedit: String,
    /// Drawn last, in order.
    pub shapes: Vec<Shape>,
}

/// Cell size in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub width: f32,
    pub height: f32,
    /// The margin around the grid.
    pub padding: f32,
    /// Room above the margin, for the tabs.
    pub top: f32,
    baseline: f32,
    line: f32,
}

struct Face {
    face: IDWriteFontFace,
    format: IDWriteTextFormat,
    glyphs: HashMap<char, u16>,
}

/// The terminal font at one size.
pub struct Fonts {
    factory: IDWriteFactory,
    faces: [Face; 4],
    label: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    badge: IDWriteTextFormat,
    layouts: HashMap<(Box<str>, usize), (IDWriteTextLayout, f32)>,
    size: f32,
    metrics: Metrics,
}

/// A graphics device. Creating one loads the graphics driver, which takes most
/// of the time needed to start, so it can be done on another thread.
pub struct Device(ID3D11Device);

// SAFETY: the device is handed over whole; only one thread uses it at a time.
unsafe impl Send for Device {}

impl Device {
    pub fn new() -> Result<Self> {
        // SAFETY: plain COM calls.
        unsafe {
            create_device(D3D_DRIVER_TYPE_HARDWARE)
                .or_else(|_| create_device(D3D_DRIVER_TYPE_WARP))
                .map(Self)
        }
    }
}

pub struct Renderer {
    context: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    swap: IDXGISwapChain2,
    /// The size of the buffers.
    buffers: (u32, u32),
    waitable: Arc<Waitable>,
    /// Asks the waiting thread to wait once.
    waiter: Sender<()>,
    waiting: bool,
    /// Whether a frame was presented that has not been waited for.
    pending: bool,
    fonts: Fonts,
    indices: Vec<u16>,
    advances: Vec<f32>,
}

impl Renderer {
    /// `hwnd` must be a window owned by the calling thread that outlives the renderer.
    /// `on_ready` is called from another thread; see `may_draw`.
    pub fn new(
        device: Device,
        hwnd: isize,
        width: u32,
        height: u32,
        fonts: Fonts,
        on_ready: impl Fn() + Send + 'static,
    ) -> Result<Self> {
        let hwnd = HWND(hwnd as *mut _);
        // SAFETY: plain COM calls on objects created here; `hwnd` is valid per the contract.
        unsafe {
            let Device(device) = device;
            let dxgi: IDXGIDevice = device.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width.max(1),
                Height: height.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let swap: IDXGISwapChain2 =
                factory.CreateSwapChainForHwnd(&device, hwnd, &desc, None, None)?.cast()?;
            // One queued frame: what is drawn is always the newest state.
            swap.SetMaximumFrameLatency(1)?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;

            let d2d: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let context =
                d2d.CreateDevice(&dxgi)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            context.SetUnitMode(D2D1_UNIT_MODE_PIXELS);
            let brush = context.CreateSolidColorBrush(&color(0), None)?;
            let waitable = Arc::new(Waitable(swap.GetFrameLatencyWaitableObject()));
            let (waiter, requests) = mpsc::channel::<()>();
            let handle = waitable.clone();
            std::thread::spawn(move || {
                for () in requests {
                    // The limit covers a display that has gone away.
                    take_turn(handle.0, 100);
                    on_ready();
                }
            });
            let mut renderer = Self {
                context,
                brush,
                swap,
                buffers: (width.max(1), height.max(1)),
                waitable,
                waiter,
                waiting: false,
                pending: true,
                fonts,
                indices: Vec::new(),
                advances: Vec::new(),
            };
            renderer.attach()?;
            Ok(renderer)
        }
    }

    pub fn set_fonts(&mut self, fonts: Fonts) {
        self.fonts = fonts;
    }

    /// Makes room for a window of this size. New buffers hold Windows up, so while
    /// the window is being dragged they get some to spare and are kept when it
    /// shrinks; Windows shows only the part that fits. `exact` trims them after.
    pub fn resize(&mut self, width: u32, height: u32, exact: bool) -> Result<()> {
        let (wanted, now) = ((width.max(1), height.max(1)), self.buffers);
        let fits = wanted.0 <= now.0 && wanted.1 <= now.1;
        if wanted == now || fits && !exact {
            return Ok(());
        }
        let spare = |n: u32| n.next_multiple_of(SPARE);
        let (width, height) = if exact { wanted } else { (spare(wanted.0), spare(wanted.1)) };
        // SAFETY: the target is released first, as ResizeBuffers requires.
        unsafe {
            self.context.SetTarget(None);
            self.swap.ResizeBuffers(
                0,
                width,
                height,
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
            )?;
        }
        self.buffers = (width, height);
        self.attach()
    }

    fn attach(&mut self) -> Result<()> {
        // SAFETY: plain COM calls on live objects.
        unsafe {
            let surface: IDXGISurface = self.swap.GetBuffer(0)?;
            let properties = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: ManuallyDrop::new(None),
            };
            let target = self.context.CreateBitmapFromDxgiSurface(&surface, Some(&properties))?;
            self.context.SetTarget(&target);
        }
        Ok(())
    }

    /// Whether a frame may be drawn now. If not, `on_ready` is called once the
    /// display can take one. Never waits: the thread that owns a window has to
    /// answer Windows at once, or moving and resizing it stutters.
    ///
    /// Read the screen state after this, so that the frame shows the latest.
    pub fn may_draw(&mut self) -> bool {
        if self.waiting {
            return false;
        }
        // SAFETY: the handle lives as long as `self`.
        if self.pending && !unsafe { take_turn(self.waitable.0, 0) } {
            // The thread ends only together with `self`.
            self.waiting = self.waiter.send(()).is_ok();
            return !self.waiting;
        }
        self.pending = false;
        true
    }

    /// Call when `on_ready` was called.
    pub fn ready(&mut self) {
        (self.waiting, self.pending) = (false, false);
    }

    /// Draws and shows one frame. After an error the renderer must be recreated.
    pub fn draw(&mut self, frame: &Frame) -> Result<()> {
        // SAFETY: plain COM calls on live objects, between BeginDraw and EndDraw.
        unsafe {
            self.context.BeginDraw();
            self.context.Clear(Some(&color(frame.background)));
            let drawn = self.draw_content(frame);
            self.context.EndDraw(None, None)?;
            drawn?;
            // Interval 0 replaces a waiting frame instead of queueing behind it, which
            // saves a whole refresh. Windows still composes it, so nothing tears.
            self.swap.Present(0, DXGI_PRESENT(0)).ok()?;
        }
        self.pending = true;
        Ok(())
    }

    unsafe fn draw_content(&mut self, frame: &Frame) -> Result<()> {
        if frame.cols == 0 {
            return Ok(());
        }
        // SAFETY: the caller is between BeginDraw and EndDraw.
        unsafe {
            for (row, cells) in frame.cells.chunks(frame.cols).enumerate() {
                let mut start = 0;
                for run in cells.chunk_by(|a, b| a.bg == b.bg) {
                    if run[0].bg != frame.background {
                        self.fill(self.cells_rect(start, row, run.len()), run[0].bg);
                    }
                    start += run.len();
                }
            }
            for (row, cells) in frame.cells.chunks(frame.cols).enumerate() {
                self.draw_row(row, cells)?;
            }
            if let Some(cursor) = frame.cursor {
                self.draw_cursor(frame, cursor)?;
            }
            for shape in &frame.shapes {
                self.draw_shape(shape);
            }
        }
        Ok(())
    }

    unsafe fn draw_shape(&self, shape: &Shape) {
        // SAFETY: as for `draw_content`.
        unsafe {
            let text = |text: &str, format: &IDWriteTextFormat, rect: Rect, rgb: u32| {
                self.brush.SetColor(&color(rgb));
                self.context.DrawText(
                    &text.encode_utf16().collect::<Vec<_>>(),
                    format,
                    &rect.into(),
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            };
            match shape {
                Shape::Fill { rect, radius, color: rgb } => {
                    self.brush.SetColor(&color(*rgb));
                    let rounded = D2D1_ROUNDED_RECT {
                        rect: (*rect).into(),
                        radiusX: *radius,
                        radiusY: *radius,
                    };
                    self.context.FillRoundedRectangle(&rounded, &self.brush);
                }
                Shape::Label { rect, text: label, color } => {
                    text(label, &self.fonts.label, *rect, *color);
                }
                Shape::Icon { rect, icon, color } => {
                    // Coloured edges, which sharpen letters, only tint thin symbols.
                    self.context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                    text(icon.encode_utf8(&mut [0; 4]), &self.fonts.icon, *rect, *color);
                    self.context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_DEFAULT);
                }
                Shape::Badge { rect, text: badge, color } => {
                    text(badge, &self.fonts.badge, *rect, *color);
                }
            }
        }
    }

    unsafe fn draw_row(&mut self, row: usize, cells: &[Cell]) -> Result<()> {
        let mut start = 0;
        for run in cells.chunk_by(|a, b| a.fg == b.fg && a.style == b.style) {
            // SAFETY: as for `draw_content`.
            unsafe { self.draw_run(row, start, run)? };
            start += run.len();
        }
        Ok(())
    }

    /// Draws cells that share a colour and style.
    unsafe fn draw_run(&mut self, row: usize, start: usize, run: &[Cell]) -> Result<()> {
        let style = run[0].style;
        let metrics = self.fonts.metrics;
        let blank = run.iter().all(|c| c.c == ' ');
        if blank && !style.underline && !style.strike {
            return Ok(());
        }
        // SAFETY: as for `draw_content`; the glyph run's arrays outlive the call.
        unsafe {
            self.brush.SetColor(&color(run[0].fg));
            self.indices.clear();
            let mut any = false;
            for (i, cell) in run.iter().enumerate() {
                let glyph = if cell.wide || cell.cluster.is_some() {
                    0
                } else {
                    self.fonts.glyph(style.face(), cell.c)
                };
                if glyph == 0 {
                    // Not in the main font: let DirectWrite find one that has it.
                    let mut buffer = [0; 4];
                    let text = cell.cluster.as_deref().unwrap_or(cell.c.encode_utf8(&mut buffer));
                    self.draw_text(text, style.face(), start + i, row)?;
                }
                any |= glyph != 0 && cell.c != ' ';
                self.indices.push(if glyph == 0 { self.fonts.glyph(0, ' ') } else { glyph });
            }
            if any {
                self.advances.resize(run.len().max(self.advances.len()), metrics.width);
                let glyphs = DWRITE_GLYPH_RUN {
                    fontFace: ManuallyDrop::new(Some(self.fonts.faces[style.face()].face.clone())),
                    fontEmSize: self.fonts.size,
                    glyphCount: run.len() as u32,
                    glyphIndices: self.indices.as_ptr(),
                    glyphAdvances: self.advances.as_ptr(),
                    ..Default::default()
                };
                let origin = self.origin(start, row);
                self.context.DrawGlyphRun(
                    Vector2 { x: origin.x, y: origin.y + metrics.baseline },
                    &glyphs,
                    None,
                    &self.brush,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                drop(ManuallyDrop::into_inner(glyphs.fontFace));
            }
            let rect = self.cells_rect(start, row, run.len());
            let line = |y: f32| D2D_RECT_F { top: y, bottom: y + metrics.line, ..rect };
            if style.underline {
                let y = (metrics.baseline + metrics.line).min(metrics.height - metrics.line);
                self.context.FillRectangle(&line(rect.top + y), &self.brush);
            }
            if style.strike {
                let y = (metrics.baseline * 0.68).round();
                self.context.FillRectangle(&line(rect.top + y), &self.brush);
            }
        }
        Ok(())
    }

    /// Draws text through font fallback, in the brush's current colour.
    unsafe fn draw_text(&mut self, text: &str, face: usize, col: usize, row: usize) -> Result<()> {
        let origin = self.origin(col, row);
        let baseline = self.fonts.metrics.baseline;
        let (layout, layout_baseline) = self.fonts.layout(text, face)?;
        // SAFETY: as for `draw_content`.
        unsafe {
            self.context.DrawTextLayout(
                Vector2 { x: origin.x, y: (origin.y + baseline - layout_baseline).round() },
                layout,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
        Ok(())
    }

    unsafe fn draw_cursor(&mut self, frame: &Frame, cursor: Cursor) -> Result<()> {
        let index = cursor.row * frame.cols + cursor.col;
        let Some(cell) = frame.cells.get(index) else { return Ok(()) };
        let rect = self.cells_rect(cursor.col, cursor.row, 1 + usize::from(cursor.wide));
        let line = self.fonts.metrics.line;
        // SAFETY: as for `draw_content`.
        unsafe {
            if !frame.preedit.is_empty() {
                let width = {
                    let (layout, _) = self.fonts.layout(&frame.preedit, 0)?;
                    let mut m = DWRITE_TEXT_METRICS::default();
                    layout.GetMetrics(&mut m)?;
                    m.widthIncludingTrailingWhitespace
                };
                self.fill(D2D_RECT_F { right: rect.left + width, ..rect }, frame.background);
                self.brush.SetColor(&color(cursor.color));
                self.draw_text(&frame.preedit, 0, cursor.col, cursor.row)?;
                let under =
                    D2D_RECT_F { top: rect.bottom - line, right: rect.left + width, ..rect };
                self.fill(under, cursor.color);
                return Ok(());
            }
            match cursor.shape {
                CursorShape::Block => {
                    self.fill(rect, cursor.color);
                    let under = Cell { fg: cell.bg, ..cell.clone() };
                    self.draw_run(cursor.row, cursor.col, &[under])?;
                }
                CursorShape::Beam => {
                    self.fill(
                        D2D_RECT_F { right: rect.left + line.max(2.0), ..rect },
                        cursor.color,
                    );
                }
                CursorShape::Underline => {
                    self.fill(
                        D2D_RECT_F { top: rect.bottom - line.max(2.0), ..rect },
                        cursor.color,
                    );
                }
                CursorShape::Hollow => {
                    self.brush.SetColor(&color(cursor.color));
                    let inset = D2D_RECT_F {
                        left: rect.left + line / 2.0,
                        top: rect.top + line / 2.0,
                        right: rect.right - line / 2.0,
                        bottom: rect.bottom - line / 2.0,
                    };
                    self.context.DrawRectangle(&inset, &self.brush, line, None);
                }
            }
        }
        Ok(())
    }

    unsafe fn fill(&self, rect: D2D_RECT_F, rgb: u32) {
        // SAFETY: as for `draw_content`.
        unsafe {
            self.brush.SetColor(&color(rgb));
            self.context.FillRectangle(&rect, &self.brush);
        }
    }

    fn origin(&self, col: usize, row: usize) -> Vector2 {
        let m = self.fonts.metrics;
        Vector2 {
            x: m.padding + col as f32 * m.width,
            y: m.top + m.padding + row as f32 * m.height,
        }
    }

    fn cells_rect(&self, col: usize, row: usize, count: usize) -> D2D_RECT_F {
        let (from, m) = (self.origin(col, row), self.fonts.metrics);
        D2D_RECT_F {
            left: from.x,
            top: from.y,
            right: from.x + count as f32 * m.width,
            bottom: from.y + m.height,
        }
    }
}

/// The handle that tells when the display can take another frame.
struct Waitable(HANDLE);

// SAFETY: event handles may be used from any thread.
unsafe impl Send for Waitable {}
// SAFETY: as above.
unsafe impl Sync for Waitable {}

impl Drop for Waitable {
    fn drop(&mut self) {
        // SAFETY: we own the handle, and the last user is gone.
        unsafe { drop(CloseHandle(self.0)) };
    }
}

/// Waits until the display can take another frame. Returns whether it can.
///
/// # Safety
/// `waitable` must be a live frame latency handle.
unsafe fn take_turn(waitable: HANDLE, ms: u32) -> bool {
    // SAFETY: the handle is live per the contract.
    unsafe {
        if WaitForSingleObject(waitable, ms) != WAIT_OBJECT_0 {
            return false;
        }
        // Frames drawn out of turn leave turns behind. Unused, they would add up
        // and let frames be drawn faster than the display shows them.
        while WaitForSingleObject(waitable, 0) == WAIT_OBJECT_0 {}
    }
    true
}

impl Fonts {
    pub fn metrics(&self) -> Metrics {
        self.metrics
    }

    /// Loads the font at `size` pixels, or a standard one if `family` is not installed.
    ///
    /// `scale` is the window's, and `padding` and `top` are in pixels.
    pub fn new(family: &str, size: f32, scale: f32, padding: f32, top: f32) -> Result<Self> {
        // SAFETY: plain COM calls; every pointer outlives its call.
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut collection = None;
            factory.GetSystemFontCollection(&mut collection, false)?;
            let collection = collection.expect("set on success");
            let wanted = HSTRING::from(family);
            let mut chosen = (w!("Consolas"), 0);
            // Cascadia ships with Windows 11 and Windows Terminal, Consolas with every Windows.
            for name in
                [PCWSTR(wanted.as_ptr()), w!("Cascadia Mono"), w!("Consolas"), w!("Courier New")]
            {
                let (mut index, mut exists) = (0, false.into());
                collection.FindFamilyName(name, &mut index, &mut exists)?;
                if exists.as_bool() {
                    chosen = (name, index);
                    break;
                }
            }
            let family = collection.GetFontFamily(chosen.1)?;
            let face = |style: usize| -> Result<Face> {
                let weight = if style & 1 != 0 {
                    DWRITE_FONT_WEIGHT_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                };
                let slant = if style & 2 != 0 {
                    DWRITE_FONT_STYLE_ITALIC
                } else {
                    DWRITE_FONT_STYLE_NORMAL
                };
                let font =
                    family.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, slant)?;
                let format = factory.CreateTextFormat(
                    chosen.0,
                    None,
                    weight,
                    slant,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!(""),
                )?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(Face { face: font.CreateFontFace()?, format, glyphs: HashMap::new() })
            };
            let faces = [face(0)?, face(1)?, face(2)?, face(3)?];

            let regular = &faces[0].face;
            let mut design = DWRITE_FONT_METRICS::default();
            regular.GetMetrics(&mut design);
            let mut zero = 0;
            regular.GetGlyphIndices(&u32::from('0'), 1, &mut zero)?;
            let mut glyph = DWRITE_GLYPH_METRICS::default();
            regular.GetDesignGlyphMetrics(&zero, 1, &mut glyph, false)?;
            let unit = size / f32::from(design.designUnitsPerEm);
            let ascent = f32::from(design.ascent) * unit;
            let gap = f32::from(design.lineGap) * unit;
            let metrics = Metrics {
                padding,
                top,
                // Whole pixels keep columns sharp and evenly spaced.
                width: (glyph.advanceWidth as f32 * unit).round().max(1.0),
                height: (ascent + f32::from(design.descent) * unit + gap).round().max(1.0),
                baseline: (ascent + gap / 2.0).round(),
                line: (f32::from(design.underlineThickness) * unit).round().max(1.0),
            };
            let interface = |name, weight, size: f32| -> Result<IDWriteTextFormat> {
                let format = factory.CreateTextFormat(
                    name,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    (size * scale).round(),
                    w!(""),
                )?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                Ok(format)
            };
            let label = interface(w!("Segoe UI"), DWRITE_FONT_WEIGHT_NORMAL, 12.0)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            label.SetTrimming(&trimming, &factory.CreateEllipsisTrimmingSign(&label)?)?;
            // Comes with Windows 10 and 11.
            let icon = interface(w!("Segoe MDL2 Assets"), DWRITE_FONT_WEIGHT_NORMAL, 10.0)?;
            icon.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let badge = interface(w!("Consolas"), DWRITE_FONT_WEIGHT_BOLD, 11.0)?;
            badge.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            Ok(Self { factory, faces, label, icon, badge, layouts: HashMap::new(), size, metrics })
        }
    }

    /// The glyph for `c`, or 0 if the font lacks it.
    fn glyph(&mut self, face: usize, c: char) -> u16 {
        let Face { face, glyphs, .. } = &mut self.faces[face];
        *glyphs.entry(c).or_insert_with(|| {
            let mut index = 0;
            // SAFETY: one code point in, one index out. Failure leaves 0, meaning missing.
            unsafe { drop(face.GetGlyphIndices(&u32::from(c), 1, &mut index)) };
            index
        })
    }

    fn layout(&mut self, text: &str, face: usize) -> Result<&(IDWriteTextLayout, f32)> {
        let key = (Box::from(text), face);
        if !self.layouts.contains_key(&key) {
            if self.layouts.len() >= MAX_LAYOUTS {
                self.layouts.clear();
            }
            let wide: Vec<u16> = text.encode_utf16().collect();
            // SAFETY: plain COM calls; `line` and `count` are valid out pointers.
            let entry = unsafe {
                let layout =
                    self.factory.CreateTextLayout(&wide, &self.faces[face].format, 1e5, 1e5)?;
                let mut line = [DWRITE_LINE_METRICS::default()];
                let mut count = 0;
                drop(layout.GetLineMetrics(Some(&mut line), &mut count));
                (layout, line[0].baseline)
            };
            self.layouts.insert(key.clone(), entry);
        }
        Ok(&self.layouts[&key])
    }
}

unsafe fn create_device(kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: `device` is a valid out pointer.
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT
                | D3D11_CREATE_DEVICE_SINGLETHREADED
                | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    Ok(device.expect("set on success"))
}

fn color(rgb: u32) -> D2D1_COLOR_F {
    let part = |shift: u32| (rgb >> shift & 0xff) as f32 / 255.0;
    D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a: 1.0 }
}

/// The installed fonts whose characters are all equally wide, by name.
pub fn fixed_width_fonts() -> Result<Vec<String>> {
    let mut names = Vec::new();
    // SAFETY: plain COM calls; every buffer is as long as stated.
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut collection = None;
        factory.GetSystemFontCollection(&mut collection, false)?;
        let collection = collection.expect("set on success");
        for i in 0..collection.GetFontFamilyCount() {
            let family = collection.GetFontFamily(i)?;
            let font: IDWriteFont1 = family.GetFont(0)?.cast()?;
            if !font.IsMonospacedFont().as_bool() || font.IsSymbolFont().as_bool() {
                continue;
            }
            let all = family.GetFamilyNames()?;
            let (mut index, mut exists) = (0, false.into());
            all.FindLocaleName(w!("en-us"), &mut index, &mut exists)?;
            let index = if exists.as_bool() { index } else { 0 };
            let mut name = vec![0; all.GetStringLength(index)? as usize + 1];
            all.GetString(index, &mut name)?;
            name.pop();
            names.push(String::from_utf16_lossy(&name));
        }
    }
    names.sort();
    Ok(names)
}
