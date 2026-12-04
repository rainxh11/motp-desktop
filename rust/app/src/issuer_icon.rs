use anyhow::{Context, Result, ensure};
use data_encoding::BASE64;
use image::{
    DynamicImage, ImageEncoder, ImageFormat, ImageReader, Limits, RgbaImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{borrow::Cow, io::Cursor, path::Path};

const SIDE: u32 = 50;
const LEGACY_INLINE_THRESHOLD: usize = 1000;
const MAX_INLINE_LENGTH: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Symbol {
    Security,
    Mail,
    Developer,
    Work,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum IssuerIcon {
    #[default]
    Initials,
    Symbol(Symbol),
    LegacyName(String),
    Image(IssuerImage),
}

impl IssuerIcon {
    pub fn is_initials(&self) -> bool {
        matches!(self, Self::Initials)
    }

    pub fn resolved_symbol(&self) -> Option<Symbol> {
        match self {
            Self::Symbol(symbol) => Some(*symbol),
            Self::LegacyName(name) => {
                let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
                let name = name.trim_end_matches(".png").to_ascii_lowercase();
                match name.as_str() {
                    "otpkey" | "otpkey_access" | "cert" | "certchip" | "keepersecurity"
                    | "okta" | "1password" | "onepassword" | "lastpass" => Some(Symbol::Security),
                    "fastmail" | "protonmail" | "zoho" => Some(Symbol::Mail),
                    "github" | "gitlab" | "bitbucket" | "npm" | "pypi" => Some(Symbol::Developer),
                    "microsoft"
                    | "salesforce"
                    | "slack"
                    | "atlassian"
                    | "notebook_account"
                    | "notebook_account_windows"
                    | "notebook_account_macos"
                    | "notebook_account_linux" => Some(Symbol::Work),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(crate) fn from_legacy_qr_options(options: &str) -> Self {
        if options.starts_with("OTPKEY.Access.") {
            return Self::LegacyName("otpkey_access".into());
        }
        if !options.starts_with("OTPKEY.Credential.") {
            return Self::Initials;
        }
        let name = if options.contains(".Windows:") {
            "notebook_account_windows"
        } else if options.contains(".macOS:") {
            "notebook_account_macos"
        } else if options.contains(".Linux:") {
            "notebook_account_linux"
        } else {
            "notebook_account"
        };
        Self::LegacyName(name.into())
    }

    pub(crate) fn from_legacy(icon: String) -> Self {
        if matches!(icon.as_str(), "" | "icon.png" | "unknown") {
            return Self::Initials;
        }
        if icon.len() > LEGACY_INLINE_THRESHOLD {
            return IssuerImage::from_base64(&icon).map_or(Self::Initials, Self::Image);
        }
        if icon.len() <= 128
            && icon
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b" /\\_-.()".contains(&byte))
        {
            return Self::LegacyName(icon);
        }
        Self::Initials
    }

    pub(crate) fn to_legacy(&self) -> Result<Cow<'_, str>> {
        match self {
            Self::LegacyName(name) => Ok(Cow::Borrowed(name)),
            Self::Image(image) => image.legacy_base64().map(Cow::Owned),
            Self::Initials | Self::Symbol(_) => Ok(Cow::Borrowed("icon.png")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuerImage(Vec<u8>);

impl IssuerImage {
    pub fn open(path: &Path) -> Result<Self> {
        ensure!(
            path.metadata()?.len() <= 10 * 1024 * 1024,
            "The issuer image exceeds 10 MB."
        );
        let mut reader = ImageReader::open(path)?.with_guessed_format()?;
        ensure!(
            matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)),
            "Choose a PNG or JPEG image."
        );
        let mut limits = Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(80 * 1024 * 1024);
        reader.limits(limits);
        Self::normalize(
            reader
                .decode()
                .context("Could not open the issuer image.")?,
        )
    }

    pub fn png(&self) -> &[u8] {
        &self.0
    }

    fn from_base64(value: &str) -> Result<Self> {
        ensure!(
            value.len() <= MAX_INLINE_LENGTH,
            "Stored issuer image is too large."
        );
        let bytes = BASE64
            .decode(value.as_bytes())
            .context("Invalid issuer image encoding.")?;
        let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
        let mut limits = Limits::default();
        limits.max_image_width = Some(256);
        limits.max_image_height = Some(256);
        limits.max_alloc = Some(2 * 1024 * 1024);
        reader.limits(limits);
        Self::normalize(reader.decode().context("Invalid stored issuer image.")?)
    }

    fn normalize(source: DynamicImage) -> Result<Self> {
        let source = source
            .resize(SIDE, SIDE, image::imageops::FilterType::Lanczos3)
            .into_rgba8();
        let mut square = RgbaImage::new(SIDE, SIDE);
        let x = i64::from((SIDE - source.width()) / 2);
        let y = i64::from((SIDE - source.height()) / 2);
        image::imageops::overlay(&mut square, &source, x, y);
        Ok(Self(encode_png(&square, CompressionType::Default)?))
    }

    fn legacy_base64(&self) -> Result<String> {
        let compact = BASE64.encode(&self.0);
        if compact.len() > LEGACY_INLINE_THRESHOLD {
            return Ok(compact);
        }
        // The original renderer recognizes inline PNGs by encoded length.
        let pixels = image::load_from_memory_with_format(&self.0, ImageFormat::Png)?.into_rgba8();
        Ok(BASE64.encode(&encode_png(&pixels, CompressionType::Uncompressed)?))
    }
}

fn encode_png(pixels: &RgbaImage, compression: CompressionType) -> Result<Vec<u8>> {
    let mut result = Vec::new();
    PngEncoder::new_with_quality(&mut result, compression, FilterType::Adaptive).write_image(
        pixels.as_raw(),
        pixels.width(),
        pixels.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(result)
}

impl Serialize for IssuerImage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&BASE64.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for IssuerImage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Cow::<str>::deserialize(deserializer)?;
        Self::from_base64(&value).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_upload_preserves_aspect_ratio_and_round_trips_native_icon_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portrait.png");
        let source = RgbaImage::from_pixel(10, 20, image::Rgba([22, 100, 220, 255]));
        source.save(&path).unwrap();
        let icon = IssuerIcon::Image(IssuerImage::open(&path).unwrap());
        let legacy_icon = icon.to_legacy().unwrap();
        assert!(legacy_icon.len() > LEGACY_INLINE_THRESHOLD);
        assert_eq!(IssuerIcon::from_legacy(legacy_icon.into_owned()), icon);
        assert_eq!(
            serde_json::from_str::<IssuerIcon>(&serde_json::to_string(&icon).unwrap()).unwrap(),
            icon
        );
        let IssuerIcon::Image(image) = icon else {
            panic!()
        };
        let pixels = image::load_from_memory(image.png()).unwrap().into_rgba8();
        assert_eq!(pixels.dimensions(), (50, 50));
        assert_eq!(pixels.get_pixel(25, 25).0, [22, 100, 220, 255]);
        assert_eq!(pixels.get_pixel(0, 25).0[3], 0);
    }

    #[test]
    fn legacy_names_round_trip_without_loading_vendor_artwork() {
        let name = "Issuers/github.png";
        let icon = IssuerIcon::from_legacy(name.into());
        assert_eq!(icon.resolved_symbol(), Some(Symbol::Developer));
        assert_eq!(icon.to_legacy().unwrap(), name);
        assert!(IssuerIcon::from_legacy("!".repeat(1200)).is_initials());
    }
}
