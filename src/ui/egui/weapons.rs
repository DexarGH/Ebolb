//! Mono weapon silhouettes for the player ESP.
//!
//! egui cannot load the game's SVG weapon icons, so every weapon id maps to a
//! small silhouette built from convex polygons. Coordinates are normalized to
//! the icon box: `x` and `y` run from 0 to 1 with `y` pointing down, and
//! [`Icon::aspect`] is the width/height ratio the box should keep.

use egui::{Color32, Painter, Rect, TextureHandle, TextureOptions};

pub struct Icon {
    /// Width divided by height.
    pub aspect: f32,
    pub parts: &'static [&'static [[f32; 2]]],
    /// Real game art baked to premultiplied-free RGBA, when available.
    pub image: Option<Image>,
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: &'static [u8],
    pub name: &'static str,
}

/// Paints an icon clipped to `rect`, tinting real art by `color`.
pub fn paint(painter: &Painter, rect: Rect, icon: &Icon, color: Color32) {
    if let Some(image) = &icon.image {
        paint_image(painter, rect, image, color);
        return;
    }
    for part in icon.parts {
        let points: Vec<egui::Pos2> = part
            .iter()
            .map(|[x, y]| {
                egui::Pos2::new(
                    rect.left() + x * rect.width(),
                    rect.top() + y * rect.height(),
                )
            })
            .collect();
        painter.add(egui::Shape::convex_polygon(
            points,
            color,
            egui::Stroke::NONE,
        ));
    }
}

fn paint_image(painter: &Painter, rect: Rect, image: &Image, color: Color32) {
    let texture = texture(painter.ctx(), image);
    let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    painter.image(texture.id(), rect, uv, color);
}

fn texture(ctx: &egui::Context, image: &Image) -> TextureHandle {
    let id = egui::Id::unique(image.name);
    if let Some(texture) = ctx.data_mut(|data| data.get_temp::<TextureHandle>(id)) {
        return texture;
    }
    let pixels: Vec<Color32> = image
        .rgba
        .chunks_exact(4)
        .map(|px| Color32::from_rgba_unmultiplied(px[0], px[1], px[2], px[3]))
        .collect();
    let pixels = if pixels.len() == (image.width * image.height) as usize {
        pixels
    } else {
        vec![Color32::TRANSPARENT; (image.width * image.height) as usize]
    };
    let color_image = egui::ColorImage::new([image.width as usize, image.height as usize], pixels);
    let texture = ctx.load_texture(image.name, color_image, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

const PISTOL: Icon = Icon {
    image: None,
    aspect: 1.9,
    parts: &[
        &[[0.26, 0.28], [0.94, 0.28], [0.94, 0.44], [0.26, 0.44]],
        &[[0.94, 0.32], [1.00, 0.32], [1.00, 0.40], [0.94, 0.40]],
        &[[0.32, 0.44], [0.52, 0.44], [0.45, 0.94], [0.24, 0.86]],
        &[[0.52, 0.44], [0.68, 0.44], [0.62, 0.58], [0.50, 0.54]],
    ],
};

const SMG: Icon = Icon {
    image: None,
    aspect: 2.0,
    parts: &[
        &[[0.02, 0.34], [0.20, 0.30], [0.22, 0.48], [0.04, 0.52]],
        &[[0.20, 0.30], [0.66, 0.30], [0.66, 0.48], [0.20, 0.48]],
        &[[0.66, 0.35], [0.90, 0.35], [0.90, 0.42], [0.66, 0.42]],
        &[[0.34, 0.48], [0.46, 0.48], [0.48, 0.88], [0.36, 0.88]],
        &[[0.56, 0.48], [0.66, 0.48], [0.60, 0.72], [0.50, 0.70]],
    ],
};

const RIFLE: Icon = Icon {
    image: None,
    aspect: 3.0,
    parts: &[
        &[[0.00, 0.34], [0.18, 0.28], [0.22, 0.52], [0.04, 0.58]],
        &[[0.30, 0.30], [0.66, 0.30], [0.66, 0.48], [0.30, 0.48]],
        &[[0.34, 0.20], [0.44, 0.20], [0.44, 0.30], [0.34, 0.30]],
        &[[0.66, 0.36], [1.00, 0.36], [1.00, 0.44], [0.66, 0.44]],
        &[[0.42, 0.48], [0.54, 0.48], [0.60, 0.84], [0.48, 0.86]],
        &[[0.28, 0.48], [0.38, 0.48], [0.33, 0.76], [0.24, 0.72]],
    ],
};

const SNIPER: Icon = Icon {
    image: None,
    aspect: 3.2,
    parts: &[
        &[[0.00, 0.36], [0.18, 0.30], [0.22, 0.54], [0.04, 0.60]],
        &[[0.28, 0.32], [0.64, 0.32], [0.64, 0.50], [0.28, 0.50]],
        &[[0.64, 0.38], [1.00, 0.38], [1.00, 0.46], [0.64, 0.46]],
        &[[0.34, 0.14], [0.60, 0.14], [0.60, 0.28], [0.34, 0.28]],
        &[[0.42, 0.28], [0.52, 0.28], [0.52, 0.32], [0.42, 0.32]],
        &[[0.38, 0.50], [0.48, 0.50], [0.52, 0.74], [0.42, 0.76]],
        &[[0.28, 0.50], [0.37, 0.50], [0.32, 0.74], [0.24, 0.70]],
    ],
};

const SHOTGUN: Icon = Icon {
    image: None,
    aspect: 2.9,
    parts: &[
        &[[0.00, 0.36], [0.18, 0.30], [0.22, 0.54], [0.04, 0.60]],
        &[[0.22, 0.32], [0.54, 0.32], [0.54, 0.50], [0.22, 0.50]],
        &[[0.54, 0.34], [1.00, 0.34], [1.00, 0.44], [0.54, 0.44]],
        &[[0.50, 0.44], [0.70, 0.44], [0.70, 0.56], [0.50, 0.56]],
        &[[0.26, 0.50], [0.37, 0.50], [0.32, 0.76], [0.22, 0.72]],
    ],
};

const LMG: Icon = Icon {
    image: None,
    aspect: 3.0,
    parts: &[
        &[[0.00, 0.34], [0.18, 0.28], [0.22, 0.52], [0.04, 0.58]],
        &[[0.30, 0.28], [0.68, 0.28], [0.68, 0.48], [0.30, 0.48]],
        &[[0.68, 0.34], [1.00, 0.34], [1.00, 0.42], [0.68, 0.42]],
        &[[0.38, 0.48], [0.60, 0.48], [0.60, 0.90], [0.38, 0.90]],
        &[[0.26, 0.48], [0.36, 0.48], [0.31, 0.74], [0.22, 0.70]],
    ],
};

const KNIFE: Icon = Icon {
    image: None,
    aspect: 2.4,
    parts: &[
        &[[0.02, 0.62], [0.26, 0.50], [0.34, 0.68], [0.10, 0.80]],
        &[[0.24, 0.46], [0.32, 0.44], [0.38, 0.64], [0.30, 0.66]],
        &[[0.32, 0.50], [0.98, 0.16], [1.00, 0.28], [0.38, 0.62]],
    ],
};

const HE_GRENADE: Icon = Icon {
    aspect: 49.0 / 64.0,
    parts: &[],
    image: Some(Image {
        width: 49,
        height: 64,
        rgba: include_bytes!("../../../icons/hegrenade_rgba.bin"),
        name: "vk_grenade_he",
    }),
};

const FLASHBANG: Icon = Icon {
    aspect: 60.0 / 64.0,
    parts: &[],
    image: Some(Image {
        width: 60,
        height: 64,
        rgba: include_bytes!("../../../icons/flashbang_rgba.bin"),
        name: "vk_grenade_flash",
    }),
};

const SMOKE_GRENADE: Icon = Icon {
    aspect: 30.0 / 64.0,
    parts: &[],
    image: Some(Image {
        width: 30,
        height: 64,
        rgba: include_bytes!("../../../icons/smokegrenade_rgba.bin"),
        name: "vk_grenade_smoke",
    }),
};

const MOLOTOV: Icon = Icon {
    aspect: 44.0 / 64.0,
    parts: &[],
    image: Some(Image {
        width: 44,
        height: 64,
        rgba: include_bytes!("../../../icons/molotov_rgba.bin"),
        name: "vk_grenade_molotov",
    }),
};

const INCENDIARY: Icon = Icon {
    aspect: 30.0 / 64.0,
    parts: &[],
    image: Some(Image {
        width: 30,
        height: 64,
        rgba: include_bytes!("../../../icons/incgrenade_rgba.bin"),
        name: "vk_grenade_incendiary",
    }),
};

const DECOY: Icon = Icon {
    aspect: 60.0 / 64.0,
    parts: &[],
    image: Some(Image {
        width: 60,
        height: 64,
        rgba: include_bytes!("../../../icons/decoy_rgba.bin"),
        name: "vk_grenade_decoy",
    }),
};

const C4: Icon = Icon {
    image: None,
    aspect: 1.3,
    parts: &[
        &[[0.10, 0.36], [0.86, 0.36], [0.86, 0.88], [0.10, 0.88]],
        &[[0.80, 0.36], [0.86, 0.36], [0.86, 0.10], [0.80, 0.10]],
        &[[0.74, 0.04], [0.92, 0.04], [0.92, 0.12], [0.74, 0.12]],
    ],
};

const TASER: Icon = Icon {
    image: None,
    aspect: 1.9,
    parts: &[
        &[[0.22, 0.34], [0.78, 0.34], [0.78, 0.50], [0.22, 0.50]],
        &[[0.26, 0.50], [0.44, 0.50], [0.38, 0.90], [0.20, 0.84]],
        &[[0.78, 0.28], [0.98, 0.24], [0.98, 0.32], [0.78, 0.36]],
        &[[0.78, 0.44], [0.98, 0.52], [0.98, 0.60], [0.78, 0.52]],
    ],
};

/// Silhouette for a CS2 item index.
pub fn icon(weapon_id: u16) -> Option<&'static Icon> {
    Some(match weapon_id {
        1..=4 | 30 | 32 | 36 | 61 | 63 | 64 => &PISTOL,
        7 | 8 | 10 | 13 | 16 | 39 | 60 => &RIFLE,
        9 | 11 | 38 | 40 => &SNIPER,
        14 | 28 => &LMG,
        17 | 19 | 23 | 24 | 26 | 33 | 34 => &SMG,
        25 | 27 | 29 | 35 => &SHOTGUN,
        31 => &TASER,
        42 | 59 => &KNIFE,
        43 => &FLASHBANG,
        44 => &HE_GRENADE,
        45 => &SMOKE_GRENADE,
        46 => &MOLOTOV,
        48 => &INCENDIARY,
        47 => &DECOY,
        49 => &C4,
        _ => return None,
    })
}

/// Rounds a weapon holds in a full magazine; `None` for melee and grenades.
pub fn magazine(weapon_id: u16) -> Option<f32> {
    Some(match weapon_id {
        1 => 7.0,
        2 => 30.0,
        3 => 20.0,
        4 => 20.0,
        30 => 18.0,
        32 => 13.0,
        36 => 13.0,
        61 => 12.0,
        63 => 12.0,
        64 => 8.0,
        7 => 30.0,
        8 => 30.0,
        10 => 25.0,
        13 => 35.0,
        16 => 30.0,
        39 => 30.0,
        60 => 20.0,
        9 => 10.0,
        11 => 20.0,
        38 => 20.0,
        40 => 10.0,
        14 => 100.0,
        28 => 150.0,
        17 => 30.0,
        19 => 50.0,
        23 => 30.0,
        24 => 25.0,
        26 => 64.0,
        33 => 30.0,
        34 => 30.0,
        25 => 7.0,
        27 => 5.0,
        29 => 7.0,
        35 => 8.0,
        31 => 1.0,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_the_common_weapon_classes() {
        assert!(icon(7).is_some());
        assert!(icon(9).is_some());
        assert!(icon(31).is_some());
        assert!(icon(42).is_some());
        assert!(icon(44).is_some());
        assert!(icon(999).is_none());
        assert_eq!(magazine(7), Some(30.0));
        assert_eq!(magazine(9), Some(10.0));
        assert_eq!(magazine(42), None);
    }

    #[test]
    fn grenade_ids_have_distinct_icons() {
        let mut seen: Vec<&'static Icon> = Vec::new();
        for id in 43..=47u16 {
            let icon = icon(id).unwrap();
            assert!(
                !seen.iter().any(|other| std::ptr::eq(*other, icon)),
                "grenade {id} reuses another grenade icon"
            );
            seen.push(icon);
        }
        assert!(!std::ptr::eq(icon(48).unwrap(), icon(46).unwrap()));
    }

    #[test]
    fn grenade_icons_use_real_game_art() {
        for id in 43..=48u16 {
            let image = icon(id)
                .and_then(|icon| icon.image.as_ref())
                .unwrap_or_else(|| panic!("grenade {id} has no baked game icon"));
            assert_eq!(
                image.rgba.len(),
                (image.width * image.height * 4) as usize,
                "grenade {id} has a truncated icon"
            );
            assert!(image.rgba.chunks_exact(4).any(|px| px[3] != 0));
        }
    }

    #[test]
    fn every_weapon_with_a_magazine_has_an_icon() {
        for id in 0..=64u16 {
            if magazine(id).is_some() {
                assert!(icon(id).is_some(), "weapon {id} has a magazine but no icon");
            }
        }
    }

    /// egui only fills convex polygons correctly, so no part may bend inwards.
    #[test]
    fn every_icon_part_is_convex() {
        for id in 0..=64u16 {
            let Some(icon) = icon(id) else {
                continue;
            };
            for part in icon.parts {
                let count = part.len();
                let mut positive = 0;
                let mut negative = 0;
                for index in 0..count {
                    let a = part[index];
                    let b = part[(index + 1) % count];
                    let c = part[(index + 2) % count];
                    let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
                    assert!(
                        cross.abs() > 1e-6,
                        "weapon {id} has a collinear or degenerate vertex"
                    );
                    if cross > 0.0 {
                        positive += 1;
                    } else {
                        negative += 1;
                    }
                }
                assert!(
                    positive == 0 || negative == 0,
                    "weapon {id} has a non-convex part"
                );
            }
        }
    }
}
