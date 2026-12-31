//! Shared material definitions, calibrated to `crates/map-render/src/shaders/tile.wgsl`.
//!
//! Every exported glTF material carries standard PBR factors (linear RGB) so it
//! looks plausible in any viewer immediately, plus `extras.manyTown` metadata so
//! engine ports such as `sdk/three/materials.js` can upgrade it to match
//! `map-render`.
use map_format::proto::{Finish, Material};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct MaterialSpec {
    pub name: &'static str,
    pub material: &'static str,
    pub finish: &'static str,
    /// Linear RGB base albedo (matches `tile.wgsl`).
    pub color: [f32; 3],
    pub alpha: f32,
    pub roughness: f32,
    pub metallic: f32,
    pub double_sided: bool,
    pub emissive: [f32; 3],
}

/// Canonical kebab-case name for a `map_format::proto::Material`.
pub fn material_slug(material: Material) -> &'static str {
    match material {
        Material::Unspecified | Material::Land => "land",
        Material::Grass => "grass",
        Material::Woodland => "woodland",
        Material::Farmland => "farmland",
        Material::Sand => "sand",
        Material::Rock => "rock",
        Material::Water => "water",
        Material::Asphalt => "asphalt",
        Material::Paving => "paving",
        Material::Kerb => "kerb",
        Material::Gravel => "gravel",
        Material::PaintWhite => "paint-white",
        Material::PaintYellow => "paint-yellow",
        Material::PaintRed => "paint-red",
        Material::Facade => "facade",
        Material::Wall => "wall",
        Material::RoofTile => "roof-tiles",
        Material::RoofFlat => "roof-flat",
        Material::Concrete => "concrete",
        Material::Rail => "rail",
        Material::Ballast => "ballast",
        Material::Pitch => "pitch",
        Material::TunnelLining => "tunnel-lining",
        Material::Metal => "metal",
        Material::Translucent => "translucent",
    }
}

/// Canonical kebab-case name for a `map_format::proto::Finish`.
pub fn finish_slug(finish: Finish) -> &'static str {
    match finish {
        Finish::Unspecified => "default",
        Finish::Ashlar => "ashlar",
        Finish::Glass => "glass",
        Finish::Marble => "marble",
        Finish::Frosted => "frosted",
        Finish::Timber => "timber",
        Finish::BoardFormed => "board-formed",
        Finish::Luminaire => "luminaire",
        Finish::VerticalTimber => "vertical-timber",
        Finish::Fabric => "fabric",
        Finish::Quay => "quay",
        Finish::Riprap => "riprap",
        Finish::Cascade => "cascade",
        Finish::WireMesh => "wire-mesh",
        Finish::Wood => "wood",
        Finish::Herringbone => "herringbone",
        Finish::Showcase => "showcase",
        Finish::Backlit => "backlit",
        Finish::Tread => "tread",
        Finish::Ribbed => "ribbed",
        Finish::ExposedAggregate => "exposed-aggregate",
        Finish::Setts => "setts",
        Finish::Albedo => "albedo",
    }
}

/// Full PBR spec for `(material, finish)` calibrated to `tile.wgsl`.
pub fn spec(material: Material, finish: Finish) -> MaterialSpec {
    let base = match material {
        Material::Unspecified | Material::Land => ([0.14, 0.16, 0.08], 1.0, 0.92, 0.0, false),
        Material::Grass => ([0.085, 0.145, 0.055], 1.0, 0.90, 0.0, false),
        Material::Woodland => ([0.055, 0.095, 0.036], 1.0, 0.94, 0.0, false),
        Material::Farmland => ([0.240, 0.225, 0.105], 1.0, 0.90, 0.0, false),
        Material::Sand => ([0.420, 0.349, 0.250], 1.0, 0.85, 0.0, false),
        Material::Rock => ([0.270, 0.262, 0.250], 1.0, 0.88, 0.0, false),
        Material::Water => ([0.015, 0.075, 0.105], 0.92, 0.12, 0.05, false),
        Material::Asphalt => ([0.097, 0.100, 0.106], 1.0, 0.72, 0.0, false),
        Material::Paving => ([0.257, 0.248, 0.233], 1.0, 0.78, 0.0, false),
        Material::Kerb => ([0.410, 0.383, 0.343], 1.0, 0.78, 0.0, false),
        Material::Gravel => ([0.355, 0.325, 0.280], 1.0, 0.90, 0.0, false),
        Material::PaintWhite => ([0.620, 0.620, 0.580], 1.0, 0.60, 0.0, false),
        Material::PaintYellow => ([0.680, 0.420, 0.075], 1.0, 0.60, 0.0, false),
        Material::PaintRed => ([0.360, 0.085, 0.060], 1.0, 0.62, 0.0, false),
        Material::Facade => ([0.450, 0.420, 0.370], 1.0, 0.82, 0.0, false),
        Material::Wall => ([0.450, 0.420, 0.370], 1.0, 0.84, 0.0, false),
        Material::RoofTile => ([0.360, 0.135, 0.075], 1.0, 0.80, 0.0, false),
        Material::RoofFlat => ([0.270, 0.265, 0.255], 1.0, 0.84, 0.0, false),
        Material::Concrete => ([0.360, 0.350, 0.335], 1.0, 0.86, 0.0, false),
        Material::Rail => ([0.220, 0.210, 0.200], 1.0, 0.35, 0.85, false),
        Material::Ballast => ([0.215, 0.195, 0.175], 1.0, 0.92, 0.0, false),
        Material::Pitch => ([0.115, 0.235, 0.085], 1.0, 0.88, 0.0, false),
        Material::TunnelLining => ([0.220, 0.215, 0.205], 1.0, 0.88, 0.0, false),
        Material::Metal => ([0.320, 0.330, 0.350], 1.0, 0.38, 0.82, false),
        Material::Translucent => ([0.300, 0.340, 0.360], 0.55, 0.20, 0.10, true),
    };
    let (mut color, mut alpha, mut roughness, mut metallic, mut double_sided) = base;
    let mut emissive = [0.0; 3];
    match finish {
        Finish::Unspecified | Finish::Albedo => {}
        Finish::Ashlar => {
            color = [0.47, 0.42, 0.35];
            roughness = 0.86;
        }
        Finish::Glass | Finish::Showcase => {
            color = [0.08, 0.13, 0.16];
            alpha = 0.78;
            roughness = 0.10;
            metallic = 0.15;
        }
        Finish::Marble => {
            color = [0.52, 0.54, 0.52];
            roughness = 0.25;
        }
        Finish::Frosted => {
            color = [0.60, 0.63, 0.61];
            alpha = 0.82;
            roughness = 0.45;
        }
        Finish::Timber | Finish::VerticalTimber | Finish::Wood => {
            color = [0.28, 0.20, 0.12];
            roughness = 0.78;
        }
        Finish::BoardFormed => {
            color = [0.34, 0.33, 0.31];
            roughness = 0.85;
        }
        Finish::Luminaire | Finish::Backlit => {
            color = [0.85, 0.82, 0.74];
            roughness = 0.30;
            emissive = [0.45, 0.40, 0.32];
        }
        Finish::Fabric => {
            color = [0.72, 0.70, 0.66];
            roughness = 0.92;
            double_sided = true;
        }
        Finish::Quay | Finish::Riprap => {
            color = [0.26, 0.26, 0.25];
            roughness = 0.85;
        }
        Finish::Cascade => {
            color = [0.55, 0.72, 0.78];
            alpha = 0.65;
            roughness = 0.15;
            double_sided = true;
        }
        Finish::WireMesh => {
            color = [0.28, 0.29, 0.30];
            alpha = 0.65;
            roughness = 0.45;
            metallic = 0.75;
            double_sided = true;
        }
        Finish::Herringbone | Finish::ExposedAggregate | Finish::Setts => {
            roughness = 0.80;
        }
        Finish::Tread | Finish::Ribbed => {
            roughness = 0.42;
            metallic = 0.80;
        }
    }
    let mat_slug = material_slug(material);
    let fin_slug = finish_slug(finish);
    MaterialSpec {
        name: if finish == Finish::Unspecified { mat_slug } else { fin_slug },
        material: mat_slug,
        finish: fin_slug,
        color,
        alpha,
        roughness,
        metallic,
        double_sided,
        emissive,
    }
}

/// Converts a 0xRRGGBB sRGB integer (as in `Run.rgb`) to linear RGB `[0..1]`.
pub fn srgb_to_linear(rgb: u32) -> [f32; 3] {
    let ch = |shift: u32| {
        let s = f32::from(((rgb >> shift) & 0xff) as u8) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    [ch(16), ch(8), ch(0)]
}
