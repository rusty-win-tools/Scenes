use crate::scene::{Desktop, Photo, Scene};
use anyhow::{Context, Result, bail, ensure};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Cursor, Read},
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf, Prefix},
};
use windows::{
    Win32::{
        Storage::FileSystem::*,
        System::WindowsProgramming::{DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE},
    },
    core::HSTRING,
};

pub const LIBRARY: &str = "scenes.json";
pub const RECOVERY: &str = "recovery.json";
const VAULT: &str = "recovery-images";
const FILE_LIMIT: u64 = 64 * 1024 * 1024;
const JSON_LIMIT: u64 = 4 * 1024 * 1024;

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        file.metadata()?.len() <= JSON_LIMIT,
        "Settings exceed 4 MiB."
    );
    Ok(Some(serde_json::from_reader(io::BufReader::new(file))?))
}

pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    ensure!(bytes.len() as u64 <= JSON_LIMIT, "Settings exceed 4 MiB.");
    pulse_ui::save(path, bytes).context("Could not write local settings")
}

pub fn library(dir: &Path) -> Result<Vec<Scene>> {
    let list = read_json::<Vec<Scene>>(&dir.join(LIBRARY))?.unwrap_or_default();
    for scene in &list {
        scene.validate()?;
    }
    Ok(list)
}

fn read_local(path: &Path) -> Result<Vec<u8>> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        bail!("Choose a local drive.")
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        bail!("Choose a local drive, not a network or device path.")
    };
    let text = path
        .to_str()
        .context("The picture path is not valid Unicode.")?;
    ensure!(
        path.is_absolute() && !text.contains('\0') && text.matches(':').count() == 1,
        "Choose a local, absolute file path."
    );
    let root = HSTRING::from(format!("{}:\\", char::from(letter)));
    let drive = unsafe { GetDriveTypeW(&root) };
    ensure!(
        matches!(drive, DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_RAMDISK),
        "Select a picture on a local disk."
    );
    let metadata = fs::metadata(path)?;
    let offline = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
        | FILE_ATTRIBUTE_RECALL_ON_OPEN;
    ensure!(
        metadata.is_file() && metadata.file_attributes() & offline.0 == 0,
        "Keep a full copy on this device first. Offline placeholders are not supported."
    );
    ensure!(metadata.len() <= FILE_LIMIT, "Picture exceeds 64 MiB.");
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    File::open(path)?
        .take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= FILE_LIMIT, "Picture exceeds 64 MiB.");
    Ok(bytes)
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn format(bytes: &[u8]) -> Result<&'static str> {
    match image::guess_format(bytes)? {
        ImageFormat::Jpeg => Ok("jpg"),
        ImageFormat::Png => Ok("png"),
        ImageFormat::Bmp => Ok("bmp"),
        _ => bail!("Only JPEG, PNG and BMP are supported."),
    }
}

pub fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    format(bytes)?;
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(320 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 40_000_000,
        "Choose an image up to 40 megapixels."
    );
    let orientation = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    Ok(picture)
}

pub struct Preview {
    pub photo: Photo,
    pub size: [u32; 2],
    pub bitmap: image::RgbaImage,
}

pub fn preview(path: PathBuf) -> Result<Preview> {
    let bytes = read_local(&path)?;
    let image = decode(&bytes)?;
    let size = [image.width(), image.height()];
    let bitmap = if size[0] > 1280 || size[1] > 900 {
        image.thumbnail(1280, 900)
    } else {
        image
    };
    Ok(Preview {
        photo: Photo {
            path,
            digest: digest(&bytes),
        },
        size,
        bitmap: bitmap.into_rgba8(),
    })
}

pub fn verify(scene: &Scene, current: &Desktop) -> Result<()> {
    let mut verified = BTreeSet::new();
    for screen in &current.screens {
        let image = scene.image(&screen.id).context("No default picture.")?;
        if verified.insert((&image.path, &image.digest)) {
            let bytes = read_local(&image.path)
                .with_context(|| format!("Cannot open {}", image.path.display()))?;
            ensure!(
                digest(&bytes) == image.digest,
                "{} has changed. Choose it again and save a new preview.",
                image.path.display()
            );
            decode(&bytes).context("Cannot decode the selected picture")?;
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct CopyInfo {
    digest: String,
    suffix: String,
}

impl CopyInfo {
    fn path(&self, dir: &Path) -> Result<PathBuf> {
        ensure!(
            self.digest.len() == 64
                && self.digest.bytes().all(|v| v.is_ascii_hexdigit())
                && matches!(self.suffix.as_str(), "jpg" | "png" | "bmp"),
            "Invalid backup filename."
        );
        Ok(dir
            .join(VAULT)
            .join(format!("{}.{}", self.digest, self.suffix)))
    }

    fn matches(&self, path: &Path) -> bool {
        read_local(path).is_ok_and(|bytes| digest(&bytes) == self.digest)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Recovery {
    pub original: Desktop,
    files: BTreeMap<PathBuf, CopyInfo>,
}

impl Recovery {
    pub fn load(dir: &Path) -> Result<Option<Self>> {
        let record = read_json::<Self>(&dir.join(RECOVERY))?;
        if let Some(point) = &record {
            point.original.validate()?;
            for s in &point.original.screens {
                point
                    .files
                    .get(&s.wallpaper)
                    .context("Missing recovery record")?
                    .path(dir)?;
            }
        }
        Ok(record)
    }

    pub fn capture(dir: &Path, current: &Desktop) -> Result<Self> {
        current.validate()?;
        fs::create_dir_all(dir.join(VAULT))?;
        let mut files = BTreeMap::new();
        for s in &current.screens {
            if files.contains_key(&s.wallpaper) {
                continue;
            }
            let bytes = read_local(&s.wallpaper).with_context(|| {
                format!(
                    "Can’t back up {}. Choose a local Picture in Windows first.",
                    s.wallpaper.display()
                )
            })?;
            decode(&bytes).context(
                "The current wallpaper cannot be backed up as a static JPEG, PNG or BMP.",
            )?;
            let info = CopyInfo {
                digest: digest(&bytes),
                suffix: format(&bytes)?.into(),
            };
            let path = info.path(dir)?;
            if !path.try_exists()? {
                pulse_ui::save(&path, bytes)?;
            }
            ensure!(
                info.matches(&path),
                "A local backup is damaged: {}",
                path.display()
            );
            files.insert(s.wallpaper.clone(), info);
        }
        Ok(Self {
            original: current.clone(),
            files,
        })
    }

    pub fn plan(&self, dir: &Path, current: &Desktop, prefer_original: bool) -> Result<Desktop> {
        let mut target = self.original.restore_onto(current)?;
        for screen in &mut target.screens {
            let info = self
                .files
                .get(&screen.wallpaper)
                .context("Missing recovery information")?;
            if !prefer_original || !info.matches(&screen.wallpaper) {
                let copy = info.path(dir)?;
                ensure!(
                    info.matches(&copy),
                    "The original and its local recovery image are missing or changed."
                );
                screen.wallpaper = copy;
            }
        }
        Ok(target)
    }
}
