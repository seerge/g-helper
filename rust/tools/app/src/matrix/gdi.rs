//! AniMe Matrix 的文字和图片用 GDI+ 绘制，与源码的 `System.Drawing` 是同一套。

use super::engine::{Image, Painter, Raster};
use crate::journal;
use crate::snapshot::wide;
use std::cell::OnceCell;
use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::UI::Shell::SHCreateMemStream;
use windows_sys::core::GUID;

const RGB24: i32 = 0x0002_1808;
const ARGB32: i32 = 0x0026_200a;
const LOCK_READ: u32 = 1;
const FRAME_DELAY: u32 = 0x5100;
const OK: Status = Ok;
const WHITE: u32 = 0xffff_ffff;
const FONT_NAMES: [&str; 2] = ["AniMe Matrix Font", "ROG Fonts v1.5"];

fn made<T>(status: Status, object: *mut T) -> Option<*mut T> {
    (status == OK && !object.is_null()).then_some(object)
}

struct Gdi {
    token: usize,
    /// `MatrixFont.Family`。
    family: *mut GpFontFamily,
    collection: *mut GpFontCollection,
}

struct Canvas {
    bitmap: *mut GpBitmap,
    graphics: *mut GpGraphics,
    size: (i32, i32),
}

impl Canvas {
    fn new(width: i32, height: i32) -> Option<Self> {
        let (mut bitmap, mut graphics) = (null_mut(), null_mut());
        unsafe {
            let status = GdipCreateBitmapFromScan0(width, height, 0, ARGB32, null(), &mut bitmap);
            let bitmap = made(status, bitmap)?;
            let mut canvas = Self {
                bitmap,
                graphics,
                size: (width, height),
            };
            let status = GdipGetImageGraphicsContext(bitmap.cast(), &mut graphics);
            canvas.graphics = made(status, graphics)?;
            Some(canvas)
        }
    }

    /// `alpha` 为 false 时与源码的 `Format24bppRgb` 相同，否则与 `GetPixel` 相同。
    fn raster(&self, alpha: bool) -> Option<Raster> {
        let (width, height) = self.size;
        let area = Rect {
            X: 0,
            Y: 0,
            Width: width,
            Height: height,
        };
        let (format, step) = if alpha { (ARGB32, 4) } else { (RGB24, 3) };
        let mut data = BitmapData::default();
        unsafe {
            if GdipBitmapLockBits(self.bitmap, &area, LOCK_READ, format, &mut data) != OK {
                return None;
            }
            let rows = (0..height as isize).map(|y| {
                let row = data
                    .Scan0
                    .cast::<u8>()
                    .cast_const()
                    .offset(y * data.Stride as isize);
                let pixels = std::slice::from_raw_parts(row, width as usize * step);
                pixels
                    .chunks_exact(step)
                    .map(|pixel| [pixel[2], pixel[1], pixel[0]])
                    .collect()
            });
            let rows = rows.collect();
            GdipBitmapUnlockBits(self.bitmap, &mut data);
            Some(rows)
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            if !self.graphics.is_null() {
                GdipDeleteGraphics(self.graphics);
            }
            GdipDisposeImage(self.bitmap.cast());
        }
    }
}

struct Font(*mut GpFont);

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { GdipDeleteFont(self.0) };
    }
}

struct Family(*mut GpFontFamily);

impl Family {
    fn named(name: &str) -> Option<Self> {
        let name = wide(name);
        let mut family = null_mut();
        let status =
            unsafe { GdipCreateFontFamilyFromName(name.as_ptr(), null_mut(), &mut family) };
        made(status, family).map(Self)
    }

    fn font(&self, size: f32, style: FontStyle) -> Option<Font> {
        font(self.0, size, style)
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        unsafe { GdipDeleteFontFamily(self.0) };
    }
}

fn font(family: *mut GpFontFamily, size: f32, style: FontStyle) -> Option<Font> {
    let mut font = null_mut();
    let status = unsafe { GdipCreateFont(family, size, style, UnitPixel, &mut font) };
    made(status, font).map(Font)
}

impl Gdi {
    fn start() -> Option<Self> {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..GdiplusStartupInput::default()
        };
        let mut token = 0;
        let status = unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
        if status != OK {
            journal::write(&format!("GDI+ start: status {status}"));
            return None;
        }
        let mut gdi = Self {
            token,
            family: null_mut(),
            collection: null_mut(),
        };
        gdi.find_font();
        Some(gdi)
    }

    /// `FindInstalled`、`LoadFile`：系统里安装的优先，其次是下载来的文件。
    fn find_font(&mut self) {
        if !self.family.is_null() {
            return;
        }
        if let Some(family) = FONT_NAMES.iter().find_map(|name| Family::named(name)) {
            self.family = family.0;
            std::mem::forget(family);
            return;
        }
        let Some(path) = font_file().filter(|path| path.exists()) else {
            return;
        };
        let path = wide(&path.to_string_lossy());
        unsafe {
            let mut collection = null_mut();
            let status = GdipNewPrivateFontCollection(&mut collection);
            let Some(collection) = made(status, collection) else {
                return;
            };
            self.collection = collection;
            let (mut family, mut found) = (null_mut(), 0);
            if GdipPrivateAddFontFile(collection, path.as_ptr()) == OK
                && GdipGetFontCollectionFamilyList(collection, 1, &mut family, &mut found) == OK
                && found > 0
            {
                self.family = family;
            }
        }
    }

    fn has_font(&self) -> bool {
        !self.family.is_null()
    }

    /// `TextFont`。
    fn text_font(&self, name: &str, size: f32) -> Option<Font> {
        if name.is_empty() {
            if self.has_font() {
                return font(self.family, size, FontStyleRegular);
            }
            return Family::named("Consolas")?.font(size, FontStyleBold);
        }
        // 其他字体按上缘高度换算，看起来与默认字体一样大。
        let family = Family::named(name)?;
        let (mut em, mut ascent) = (0, 0);
        unsafe {
            GdipGetEmHeight(family.0, FontStyleRegular, &mut em);
            GdipGetCellAscent(family.0, FontStyleRegular, &mut ascent);
        }
        let scale = 1.1 * f32::from(em) / f32::from(ascent.max(1));
        family.font(size * scale, FontStyleRegular)
    }

    /// `DrawTextBitmap`：`y` 是文字的上缘。
    fn text(&self, text: &str, name: &str, size: f32, height: i32, y: f32) -> Option<Raster> {
        if text.is_empty() {
            return None;
        }
        let font = self.text_font(name, size)?;
        let text = wide(text);
        let mut area = RectF::default();
        let measure = Canvas::new(1, 1)?;
        unsafe {
            let status = GdipMeasureString(
                measure.graphics,
                text.as_ptr(),
                -1,
                font.0,
                &RectF::default(),
                null(),
                &mut area,
                null_mut(),
                null_mut(),
            );
            let width = area.Width.ceil() as i32;
            if status != OK || width <= 0 {
                return None;
            }
            let canvas = Canvas::new(width, height)?;
            GdipSetCompositingQuality(canvas.graphics, CompositingQualityHighQuality);
            GdipSetSmoothingMode(canvas.graphics, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(canvas.graphics, TextRenderingHintSingleBitPerPixel);
            let mut brush = null_mut();
            let brush = made(GdipCreateSolidFill(WHITE, &mut brush), brush)?;
            let place = RectF {
                Y: y,
                ..RectF::default()
            };
            GdipDrawString(
                canvas.graphics,
                text.as_ptr(),
                -1,
                font.0,
                &place,
                null(),
                brush.cast(),
            );
            GdipDeleteBrush(brush.cast());
            canvas.raster(false)
        }
    }
}

impl Drop for Gdi {
    fn drop(&mut self) {
        unsafe {
            if !self.family.is_null() {
                GdipDeleteFontFamily(self.family);
            }
            if !self.collection.is_null() {
                GdipDeletePrivateFontCollection(&mut self.collection);
            }
            GdiplusShutdown(self.token);
        }
    }
}

/// 内存里的一张图片，原来的文件不会一直占用着。
struct Picture {
    image: *mut GpImage,
    stream: *mut c_void,
    size: (i32, i32),
    dimension: GUID,
    frames: usize,
}

impl Picture {
    fn load(path: &str) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        unsafe {
            let stream = SHCreateMemStream(bytes.as_ptr(), u32::try_from(bytes.len()).ok()?);
            if stream.is_null() {
                return None;
            }
            let mut picture = Self {
                image: null_mut(),
                stream,
                size: (0, 0),
                dimension: GUID::from_u128(0),
                frames: 1,
            };
            let mut image = null_mut();
            let status = GdipLoadImageFromStream(stream, &mut image);
            picture.image = made(status, image)?;
            let (mut width, mut height, mut frames) = (0, 0, 0);
            GdipGetImageWidth(image, &mut width);
            GdipGetImageHeight(image, &mut height);
            GdipImageGetFrameDimensionsList(image, &mut picture.dimension, 1);
            GdipImageGetFrameCount(image, &picture.dimension, &mut frames);
            picture.size = (width as i32, height as i32);
            picture.frames = (frames as usize).max(1);
            Some(picture)
        }
    }
}

impl Image for Picture {
    fn size(&self) -> (i32, i32) {
        self.size
    }

    fn frames(&self) -> usize {
        self.frames
    }

    fn select(&self, frame: usize) {
        unsafe { GdipImageSelectActiveFrame(self.image, &self.dimension, frame as u32) };
    }

    fn delays(&self) -> Option<Vec<u8>> {
        unsafe {
            let mut size = 0;
            if GdipGetPropertyItemSize(self.image, FRAME_DELAY, &mut size) != OK || size == 0 {
                return None;
            }
            let count = (size as usize).div_ceil(size_of::<PropertyItem>());
            let mut buffer = vec![MaybeUninit::<PropertyItem>::zeroed(); count];
            let item = buffer.as_mut_ptr().cast::<PropertyItem>();
            if GdipGetPropertyItem(self.image, FRAME_DELAY, size, item) != OK {
                return None;
            }
            let value = (*item).value.cast::<u8>().cast_const();
            Some(std::slice::from_raw_parts(value, (*item).length as usize).to_vec())
        }
    }

    fn draw(&self, canvas: (i32, i32), place: [f32; 4], quality: i32) -> Option<Raster> {
        let canvas = Canvas::new(canvas.0, canvas.1)?;
        let [x, y, width, height] = place;
        unsafe {
            GdipSetInterpolationMode(canvas.graphics, quality);
            GdipSetCompositingQuality(canvas.graphics, CompositingQualityHighQuality);
            GdipSetSmoothingMode(canvas.graphics, SmoothingModeAntiAlias);
            GdipDrawImageRect(canvas.graphics, self.image, x, y, width, height);
        }
        canvas.raster(true)
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // 图片要用到流，先放开图片。
        unsafe {
            if !self.image.is_null() {
                GdipDisposeImage(self.image);
            }
            let table = *self
                .stream
                .cast::<*const unsafe extern "system" fn(*mut c_void) -> u32>();
            // `IUnknown::Release` 是第三个方法。
            (*table.add(2))(self.stream);
        }
    }
}

/// 第一次画东西时才启动 GDI+。
#[derive(Default)]
pub struct GdiPainter(OnceCell<Option<Gdi>>);

impl GdiPainter {
    fn gdi(&self) -> Option<&Gdi> {
        self.0.get_or_init(Gdi::start).as_ref()
    }
}

impl Painter for GdiPainter {
    fn has_font(&self) -> bool {
        self.gdi().is_some_and(Gdi::has_font)
    }

    fn find_font(&mut self) {
        if let Some(Some(gdi)) = self.0.get_mut() {
            gdi.find_font();
        }
    }

    fn text(&self, text: &str, name: &str, size: f32, height: i32, y: f32) -> Option<Raster> {
        self.gdi()?.text(text, name, size, height, y)
    }

    fn open(&self, path: &str) -> Option<Box<dyn Image>> {
        self.gdi()?;
        Some(Box::new(Picture::load(path)?))
    }
}

/// 下载的字体放在本应用的目录里；G-Helper 下载过的也能用。
fn font_file() -> Option<PathBuf> {
    let own = journal::path("matrix.otf")?;
    let other = own.parent()?.parent()?.join("GHelper").join("matrix.otf");
    Some(if own.exists() || !other.exists() {
        own
    } else {
        other
    })
}

/// `MatrixFont.Download`：从 ASUS 下载 ROG 字体并解开安装包，不安装到系统。
pub fn download_font() -> bool {
    let folder = std::env::temp_dir().join("AsusLaptopControlFont");
    let result = unpack_font(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    match result {
        Result::Ok(()) => journal::write("matrix font downloaded"),
        Err(ref error) => journal::write(&format!("matrix font: {error}")),
    }
    result.is_ok()
}

fn unpack_font(folder: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let failed = |error: std::io::Error| error.to_string();
    std::fs::create_dir_all(folder).map_err(failed)?;
    let archive = folder.join("font.zip");
    let bytes = crate::updates::download(
        "dlcdnets.asus.com",
        "/pub/ASUS/GamingNB/AppforWin10/ROGFont/ROG_Font_V1.5.zip",
    )?;
    std::fs::write(&archive, bytes).map_err(failed)?;
    let system = std::env::var("SystemRoot").map_err(|error| error.to_string())?;
    let system = Path::new(&system).join("System32");
    let run = |program: &str, arguments: &[&std::ffi::OsStr]| {
        let status = std::process::Command::new(system.join(program))
            .args(arguments)
            .creation_flags(NO_WINDOW)
            .status()
            .map_err(failed)?;
        status
            .success()
            .then_some(())
            .ok_or_else(|| format!("{program}: {status}"))
    };
    let arguments = [
        "-xf".as_ref(),
        archive.as_os_str(),
        "-C".as_ref(),
        folder.as_os_str(),
    ];
    run("tar.exe", &arguments)?;
    let package = find_file(folder, "msi").ok_or("no installer in the font archive")?;
    // `/a` 只解开文件，不登记到系统。
    let mut target = std::ffi::OsString::from("TARGETDIR=");
    target.push(folder);
    let arguments = ["/a".as_ref(), package.as_os_str(), "/qn".as_ref(), &target];
    run("msiexec.exe", &arguments)?;
    let font = find_file(folder, "otf").ok_or("no font in the installer")?;
    let target = journal::path("matrix.otf").ok_or("no settings folder")?;
    std::fs::copy(font, target).map(|_| ()).map_err(failed)
}

fn find_file(folder: &Path, extension: &str) -> Option<PathBuf> {
    let entries: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    let matches = |path: &&PathBuf| {
        path.extension()
            .is_some_and(|found| found.eq_ignore_ascii_case(extension))
    };
    entries.iter().find(matches).cloned().or_else(|| {
        let folders = entries.iter().filter(|path| path.is_dir());
        folders
            .into_iter()
            .find_map(|path| find_file(path, extension))
    })
}
