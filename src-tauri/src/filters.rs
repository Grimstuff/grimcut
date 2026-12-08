//! Video filter helpers: contain sizing, drawtext, chroma key, and motion expressions.

use crate::types::{even_dim, CompLayerDto, CompTextDto, KeyDto};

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

/// Piecewise-linear FFmpeg time expression over `[0, dur]` for a single motion-key span.
pub(crate) fn motion_lerp_expr(start: f64, end: f64, dur: f64) -> String {
    let delta = end - start;
    if delta.abs() < 1e-4 || dur <= 1e-4 {
        format!("{start:.4}")
    } else {
        format!("{start:.4}+({delta:.4})*min(1,max(0,t/{dur:.6}))")
    }
}

/// Static or per-frame animated `scale` filter for a composite layer.
pub(crate) fn layer_scale_filter(layer: &CompLayerDto, canvas_w: i32, canvas_h: i32, dur: f64) -> String {
    let sx0 = layer.scale_x.unwrap_or(layer.scale);
    let sy0 = layer.scale_y.unwrap_or(layer.scale);
    let sx1 = layer.end_scale_x.unwrap_or(sx0);
    let sy1 = layer.end_scale_y.unwrap_or(sy0);
    let (dw0, dh0) = contain_wh(layer.src_width, layer.src_height, canvas_w, canvas_h, sx0, sy0);
    let (dw1, dh1) = contain_wh(layer.src_width, layer.src_height, canvas_w, canvas_h, sx1, sy1);
    if dw0 == dw1 && dh0 == dh1 {
        format!("scale={dw0}:{dh0}:flags=bicubic")
    } else {
        let w_expr = motion_lerp_expr(dw0 as f64, dw1 as f64, dur);
        let h_expr = motion_lerp_expr(dh0 as f64, dh1 as f64, dur);
        format!("scale=w='max(2,trunc(({w_expr})/2)*2)':h='max(2,trunc(({h_expr})/2)*2)':eval=frame:flags=bicubic")
    }
}

/// Optional static or per-frame animated `rotate` filter (prefixed with `,` when present).
pub(crate) fn layer_rotate_filter(layer: &CompLayerDto, dur: f64) -> String {
    let r0 = layer.rotation;
    let r1 = layer.end_rotation.unwrap_or(r0);
    let deg2rad = std::f64::consts::PI / 180.0;
    if (r1 - r0).abs() > 0.05 {
        let expr = motion_lerp_expr(r0 * deg2rad, r1 * deg2rad, dur);
        format!(",rotate=a='{expr}':ow='hypot(iw,ih)':oh='hypot(iw,ih)':c=none")
    } else if r0.abs() > 0.05 {
        format!(",rotate={:.6}:ow=rotw(iw):oh=roth(ih):c=none", r0 * deg2rad)
    } else {
        String::new()
    }
}

/// Static or per-frame animated `overlay` placement filter for a composite layer.
pub(crate) fn layer_overlay_filter(
    prev: &str,
    lab: &str,
    out: &str,
    layer: &CompLayerDto,
    dur: f64,
) -> String {
    let x1 = layer.end_x.unwrap_or(layer.x);
    let y1 = layer.end_y.unwrap_or(layer.y);
    let anim_x = (x1 - layer.x).abs() > 0.05;
    let anim_y = (y1 - layer.y).abs() > 0.05;
    if !anim_x && !anim_y {
        format!(
            "[{prev}][{lab}]overlay=x=(main_w-overlay_w)/2+{x:.2}:y=(main_h-overlay_h)/2+{y:.2}:shortest=1:format=auto[{out}];",
            x = layer.x,
            y = layer.y
        )
    } else {
        let x_expr = motion_lerp_expr(layer.x, x1, dur);
        let y_expr = motion_lerp_expr(layer.y, y1, dur);
        format!(
            "[{prev}][{lab}]overlay=x='(main_w-overlay_w)/2+({x_expr})':y='(main_h-overlay_h)/2+({y_expr})':shortest=1:format=auto[{out}];"
        )
    }
}

pub(crate) fn drawtext_filter(src: &str, dst: &str, tx: &CompTextDto, _w: i32, _h: i32, dur: f64) -> String {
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
    let x1 = tx.end_x.unwrap_or(tx.x);
    let y1 = tx.end_y.unwrap_or(tx.y);
    let (x_arg, y_arg) = if (x1 - tx.x).abs() > 0.05 || (y1 - tx.y).abs() > 0.05 {
        (
            format!("'(w-text_w)/2+({})'", motion_lerp_expr(tx.x, x1, dur)),
            format!("'(h-text_h)/2+({})'", motion_lerp_expr(tx.y, y1, dur)),
        )
    } else {
        (
            format!("(w-text_w)/2+{:.2}", tx.x),
            format!("(h-text_h)/2+{:.2}", tx.y),
        )
    };
    format!(
        "[{src}]drawtext=fontfile='{font}':text='{escaped}':fontsize={size}:fontcolor={color}:x={x_arg}:y={y_arg}{extra}[{dst}];",
        font = font_file(&tx.font_family),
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

    #[test]
    fn motion_expressions_emit_static_or_animated_filters() {
        let mut layer = CompLayerDto {
            source_path: "a.mp4".into(),
            source_start: 0.0,
            source_end: 2.0,
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            scale_x: Some(1.0),
            scale_y: Some(1.0),
            rotation: 0.0,
            end_x: None,
            end_y: None,
            end_scale_x: None,
            end_scale_y: None,
            end_rotation: None,
            src_width: 1920,
            src_height: 1080,
            blur: 0.0,
            key: None,
        };
        assert_eq!(layer_scale_filter(&layer, 1920, 1080, 2.0), "scale=1920:1080:flags=bicubic");
        assert_eq!(layer_rotate_filter(&layer, 2.0), "");
        assert!(!layer_overlay_filter("bg0", "l0_0", "v0", &layer, 2.0).contains("min(1,max(0"));

        layer.end_x = Some(200.0);
        layer.end_scale_x = Some(1.5);
        layer.end_scale_y = Some(1.5);
        layer.end_rotation = Some(90.0);
        assert!(layer_scale_filter(&layer, 1920, 1080, 2.0).contains("eval=frame"));
        assert!(layer_rotate_filter(&layer, 2.0).contains("ow='hypot(iw,ih)'"));
        assert!(layer_overlay_filter("bg0", "l0_0", "v0", &layer, 2.0).contains("200.0000"));
    }
}

