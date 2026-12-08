//! Video filter helpers: contain sizing, drawtext, chroma key, and motion expressions.

use crate::types::{even_dim, CompTextDto, KeyDto};

pub(crate) fn contain_wh(src_w: i32, src_h: i32, canvas_w: i32, canvas_h: i32, scale_x: f64, scale_y: f64) -> (i32, i32) {
    let sw = src_w.max(2) as f64;
    let sh = src_h.max(2) as f64;
    let fit = (canvas_w as f64 / sw).min(canvas_h as f64 / sh);
    (
        even_dim((sw * fit * scale_x.max(0.02)) as i32, 2),
        even_dim((sh * fit * scale_y.max(0.02)) as i32, 2),
    )
}

fn font_file(family: &str) -> String {
    let n = family.to_ascii_lowercase();
    let file = if n.contains("arial") {
        "arial.ttf"
    } else if n.contains("georgia") {
        "georgia.ttf"
    } else if n.contains("times") {
        "times.ttf"
    } else if n.contains("verdana") {
        "verdana.ttf"
    } else if n.contains("comic") {
        "comic.ttf"
    } else if n.contains("impact") {
        "impact.ttf"
    } else if n.contains("courier") {
        "cour.ttf"
    } else if n.contains("trebuchet") {
        "trebuc.ttf"
    } else {
        "segoeui.ttf"
    };
    format!("C\\:/Windows/Fonts/{file}")
}

pub(crate) fn drawtext_filter(src: &str, dst: &str, tx: &CompTextDto, _w: i32, _h: i32) -> String {
    let escaped = tx
        .text
        .replace('\\', "\\\\\\\\")
        .replace(':', "\\:")
        .replace('\'', "\u{2019}")
        .replace('%', "%%");
    let size = tx.font_size.max(8.0);
    let color = tx.color.trim_start_matches('#').trim();
    let color = if color.is_empty() { "ffffff" } else { color };
    let ink = contrast_ink(color);
    let mut extra = String::new();
    if tx.stroke {
        let bw = (size * 0.07).max(1.0);
        extra.push_str(&format!(":borderw={bw:.1}:bordercolor={ink}"));
    }
    if tx.shadow {
        let sx = (size * 0.05).max(1.0);
        let sy = (size * 0.07).max(1.0);
        extra.push_str(&format!(":shadowx={sx:.1}:shadowy={sy:.1}:shadowcolor=000000@0.75"));
    }
    format!(
        "[{src}]drawtext=fontfile='{font}':text='{escaped}':fontsize={size}:fontcolor={color}:x=(w-text_w)/2+{x:.2}:y=(h-text_h)/2+{y:.2}{extra}[{dst}];",
        font = font_file(&tx.font_family),
        x = tx.x,
        y = tx.y,
    )
}

fn contrast_ink(hex: &str) -> &'static str {
    let h = hex.trim_start_matches('#');
    if h.len() < 6 {
        return "000000";
    }
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(255) as f64;
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(255) as f64;
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(255) as f64;
    if 0.2126 * r + 0.7152 * g + 0.0722 * b > 140.0 {
        "000000"
    } else {
        "ffffff"
    }
}

/// `#rrggbb` → (r, g, b); bad input falls back to chroma green.
fn hex_rgb(hex: &str) -> (u8, u8, u8) {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return (0, 177, 64);
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    (p(0), p(2), p(4))
}

/// Blue screen (vs green): picks the despill channel and CorridorKey's blue model.
pub(crate) fn key_is_blue(hex: &str) -> bool {
    let (r, g, b) = hex_rgb(hex);
    b > g && b > r
}

/// Chroma key chain inserted right after a layer's trim (source resolution), starting with a
/// comma. Mirrors the preview shader in src/lib/keyGl.ts: RGB → BT.601 full-range YUV so the
/// key color's chroma matches, `chromakey`, then choke (erosion) / feather (gblur) on the
/// matte alone, then `despill` toward the mean of the other two channels.
pub(crate) fn key_filter(k: &KeyDto, lab: &str) -> String {
    let (r, g, b) = hex_rgb(&k.color);
    let sim = k.similarity.clamp(0.0001, 1.0);
    let blend = k.blend.clamp(0.0, 1.0);
    let mut out = format!(
        ",format=gbrap,scale=out_color_matrix=bt601:out_range=pc,format=yuva444p,chromakey=color=0x{r:02x}{g:02x}{b:02x}:similarity={sim:.4}:blend={blend:.4}"
    );
    let choke = k.choke.clamp(0.0, 8.0).round() as usize;
    let feather = k.feather.clamp(0.0, 8.0);
    if choke > 0 || feather > 0.05 {
        let mut matte = String::from("alphaextract");
        for _ in 0..choke {
            matte.push_str(",erosion");
        }
        if feather > 0.05 {
            matte.push_str(&format!(",gblur=sigma={feather:.2}"));
        }
        out.push_str(&format!(
            ",split[{lab}ka][{lab}kb];[{lab}kb]{matte}[{lab}km];[{lab}ka][{lab}km]alphamerge"
        ));
    }
    let spill = k.spill.clamp(0.0, 1.0);
    if spill > 0.001 {
        let green = g >= b && g > r;
        let blue = key_is_blue(&k.color);
        if green || blue {
            let (ty, gs, bs) = if green { ("green", -spill, 0.0) } else { ("blue", 0.0, -spill) };
            out.push_str(&format!(
                ",format=gbrap,despill=type={ty}:mix=0.5:expand=0:red=0:green={gs:.3}:blue={bs:.3}:brightness=0:alpha=0"
            ));
        }
    }
    out
}


#[cfg(test)]
mod key_tests {
    use super::*;

    fn k(color: &str, choke: f64, feather: f64, spill: f64) -> KeyDto {
        KeyDto { color: color.into(), similarity: 0.12, blend: 0.08, choke, feather, spill }
    }

    #[test]
    fn plain_key_is_one_chain() {
        let f = key_filter(&k("#00b140", 0.0, 0.0, 0.8), "l0_1");
        assert!(f.starts_with(",format=gbrap,scale=out_color_matrix=bt601"));
        assert!(f.contains("chromakey=color=0x00b140:similarity=0.1200:blend=0.0800"));
        assert!(f.contains("despill=type=green") && f.contains("green=-0.800"));
        assert!(!f.contains("split"));
    }

    #[test]
    fn choke_and_feather_work_on_the_matte() {
        let f = key_filter(&k("#1030e0", 2.0, 1.5, 0.5), "l3_1");
        assert!(f.contains("[l3_1kb]alphaextract,erosion,erosion,gblur=sigma=1.50[l3_1km]"));
        assert!(f.contains("[l3_1ka][l3_1km]alphamerge"));
        assert!(f.contains("despill=type=blue") && f.contains("blue=-0.500"));
    }

    #[test]
    fn non_screen_colors_skip_despill() {
        let f = key_filter(&k("#d02020", 0.0, 0.0, 1.0), "x");
        assert!(!f.contains("despill"));
    }
}

