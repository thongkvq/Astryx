//! Cac widget ve cua man TURZX: value, gauge, bar, graph, clock, image.

use astryx_core::history::History;
use serde_json::{Map, Number, Value};

use super::clock::{isoformat_seconds, local_time, strftime};
use super::media::{fit_rgba, gif_frame_index, resolve_path};
use super::rect::{get_rect_layer_index, make_prism_image};
use super::textdraw::{draw_text_block, draw_text_styled, TextFill};
use super::util::*;
use super::Renderer;
use crate::pil::core::{Box as PBox, PasteSrc};
use crate::pil::draw::{Ink, Joint};
use crate::pil::filter::gaussian_blur;
use crate::pil::resample::Resample;
use crate::pil::{chops, Color, Image, Mode};

const DEFAULT_FONT: &str = "BeVietnamPro-Regular";
const DEFAULT_NUM_FONT: &str = "ChakraPetch-Bold";

fn prop_bool_default(props: Option<&Map<String, Value>>, key: &str, default: bool) -> bool {
    match prop(props, key) {
        Some(v) => truthy(v),
        None => default,
    }
}

fn int_default_catch(props: Option<&Map<String, Value>>, key: &str, default: i64) -> i64 {
    match prop(props, key) {
        Some(v) => py_int(v).unwrap_or(default),
        None => default,
    }
}

fn int_falsy_catch(props: Option<&Map<String, Value>>, key: &str, default: i64) -> i64 {
    match prop(props, key) {
        Some(v) if truthy(v) => py_int(v).unwrap_or(default),
        _ => default,
    }
}

fn data_get(data: &Value, src: &str) -> Option<Value> {
    data.as_object().and_then(|o| o.get(src)).cloned()
}

fn i32_of(v: i64) -> Res<i32> {
    i32::try_from(v).map_err(|_| err("so qua lon"))
}

fn u32_of(v: i64) -> Res<u32> {
    u32::try_from(v).map_err(|_| err("so qua lon"))
}

fn key_f(k: &mut String, f: f64) {
    k.push_str(&format!("{:016x},", f.to_bits()));
}
fn key_i(k: &mut String, v: i64) {
    k.push_str(&format!("{},", v));
}
fn key_s(k: &mut String, s: &str) {
    k.push_str(&format!("{}:{},", s.len(), s));
}
fn key_c(k: &mut String, c: [u8; 4]) {
    k.push_str(&format!("{:02x}{:02x}{:02x}{:02x},", c[0], c[1], c[2], c[3]));
}

fn clamp_frac(x: f64) -> f64 {
    // max(0.0, min(1.0, x)) kieu Python
    let m = if x < 1.0 { x } else { 1.0 };
    if m > 0.0 {
        m
    } else {
        0.0
    }
}

fn sector_poly(
    cx: f64,
    cy: f64,
    r_out: f64,
    r_in: f64,
    a0: f64,
    a1: f64,
    steps: i64,
) -> Vec<(f64, f64)> {
    let mut pts: Vec<(f64, f64)> = Vec::with_capacity((steps as usize + 1) * 2);
    for k in 0..=steps {
        let a = (a0 + (a1 - a0) * (k as f64 / steps as f64)).to_radians();
        pts.push((cx + r_out * a.cos(), cy + r_out * a.sin()));
    }
    for k in (0..=steps).rev() {
        let a = (a0 + (a1 - a0) * (k as f64 / steps as f64)).to_radians();
        pts.push((cx + r_in * a.cos(), cy + r_in * a.sin()));
    }
    pts
}

fn skew_box_poly(x0: f64, y0: f64, x1: f64, y1: f64, skew: i64) -> Vec<(f64, f64)> {
    if skew >= 0 {
        let s = skew as f64;
        vec![(x0 + s, y0), (x1, y0), (x1 - s, y1), (x0, y1)]
    } else {
        let s = (-skew) as f64;
        vec![(x0, y0), (x1 - s, y0), (x1, y1), (x0 + s, y1)]
    }
}

fn composite_clipped(canvas: &mut Image, layer: &Image, x: i64, y: i64) -> Res<()> {
    let sx = if x < 0 { -x } else { 0 };
    let sy = if y < 0 { -y } else { 0 };
    let dx = if x > 0 { x } else { 0 };
    let dy = if y > 0 { y } else { 0 };
    let cw = (layer.width() as i64 - sx).min(canvas.width() as i64 - dx);
    let ch = (layer.height() as i64 - sy).min(canvas.height() as i64 - dy);
    if cw <= 0 || ch <= 0 {
        return Ok(());
    }
    if sx != 0 || sy != 0 || cw < layer.width() as i64 || ch < layer.height() as i64 {
        let cropped = layer.crop(
            sx as i32,
            sy as i32,
            (sx + cw) as i32,
            (sy + ch) as i32,
        )?;
        canvas.alpha_composite(&cropped, (dx as i32, dy as i32))?;
    } else {
        canvas.alpha_composite(layer, (dx as i32, dy as i32))?;
    }
    Ok(())
}

pub(super) fn is_stale_quota(wd: &Value, data: &Value) -> bool {
    let src = str_prop(props_of(wd), "source", "");
    let Some(id) = src.strip_prefix("quota_") else {
        return false;
    };
    if let Some(pools) = data.get("quota_stale_pools").and_then(Value::as_array) {
        let pool_id = id.split('_').next().unwrap_or(id);
        return pools.iter().any(|pool| pool.as_str() == Some(pool_id));
    }
    data.get("quota_stale").is_some_and(truthy)
}

fn mark_stale(wd: &Value, labels: Option<&Value>) -> Res<Value> {
    let mut props: Map<String, Value> = props_of(wd).cloned().unwrap_or_default();
    let src = str_prop(Some(&props), "source", "");
    let label = widget_label(Some(&props), &src, labels)?;
    props.insert(
        "label".to_string(),
        Value::String(format!("{} · cũ", label)),
    );
    props.insert(
        "label_color".to_string(),
        Value::String("#ffb826".to_string()),
    );
    props.insert("color".to_string(), Value::String("#6b7486".to_string()));
    props.insert("warn".to_string(), Value::Number(Number::from(0)));
    props.insert("hot".to_string(), Value::Number(Number::from(0)));
    let mut out = wd.as_object().cloned().unwrap_or_default();
    out.insert("props".to_string(), Value::Object(props));
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stale_quota_matches_pool_id_and_supports_legacy_data() {
        let plus = json!({"props": {"source": "quota_chatgpt_5h", "label": "GPT Plus"}});
        let biz = json!({"props": {"source": "quota_chatgptbiz_5h", "label": "GPT Biz"}});
        let plus_total = json!({"props": {"source": "quota_chatgpt"}});
        let cpu = json!({"props": {"source": "cpu_temp"}});
        let stale_plus = json!({"quota_stale": false, "quota_stale_pools": ["chatgpt"]});
        assert!(is_stale_quota(&plus, &stale_plus));
        assert!(is_stale_quota(&plus_total, &stale_plus));
        assert!(!is_stale_quota(&biz, &stale_plus));
        assert_eq!(
            mark_stale(&plus, None).unwrap()["props"]["label"],
            "GPT Plus · cũ"
        );

        let stale_biz = json!({"quota_stale": false, "quota_stale_pools": ["chatgptbiz"]});
        assert!(is_stale_quota(&biz, &stale_biz));
        assert!(!is_stale_quota(&plus, &stale_biz));
        let legacy = json!({"quota_stale": true});
        assert!(is_stale_quota(&plus, &legacy));
        assert!(is_stale_quota(&biz, &legacy));
        assert!(!is_stale_quota(&cpu, &legacy));
    }

    #[test]
    fn render_key_changes_when_the_stale_widget_changes() {
        let layout = json!({"widgets": [
            {"type": "value", "props": {"source": "quota_chatgpt_5h"}},
            {"type": "value", "props": {"source": "quota_chatgptbiz_5h"}},
        ]});
        let mut data = json!({
            "quota_chatgpt_5h": 25,
            "quota_chatgptbiz_5h": 75,
            "quota_stale_pools": ["chatgpt"],
        });
        let mut renderer = Renderer::new(".", ".");
        let plus_key = renderer.render_key(&layout, &data, None, 0.0).unwrap();
        data["quota_stale_pools"] = json!(["chatgptbiz"]);
        let biz_key = renderer.render_key(&layout, &data, None, 0.0).unwrap();
        assert_ne!(plus_key, biz_key);
    }
}

impl Renderer {
    pub(super) fn clock_text(&self, wd: &Value, t: f64) -> String {
        let props = props_of(wd);
        let fmt = str_prop(props, "format", "%H:%M");
        match local_time(t, self.tz_offset_secs) {
            Some(lt) => {
                if fmt.contains('\0') {
                    isoformat_seconds(&lt)
                } else {
                    strftime(&lt, &fmt)
                }
            }
            None => crate::turzx::util::py_float_str(t),
        }
    }

    pub(super) fn draw_value(
        &self,
        layer: &mut Image,
        wd: &Value,
        data: &Value,
        labels: Option<&Value>,
        pad: i32,
    ) -> Res<()> {
        let w_full = layer.width() as i32;
        let h_full = layer.height() as i32;
        let w = (w_full - 2 * pad).max(1);
        let h = (h_full - 2 * pad).max(1);
        let props = props_of(wd);
        let src = str_prop(props, "source", "");
        let raw = data_get(data, &src);
        let val = to_float(raw.as_ref());
        let unit = widget_unit(props, raw.as_ref(), &src)?;
        let label = widget_label(props, &src, labels)?;
        let show_label = prop_bool_default(props, "show_label", true) && !label.is_empty();
        let align = str_prop(props, "align", "left");
        let label_size = int_falsy(props, "label_size", 16)?;
        let value_size = int_falsy(props, "size", 48)?;
        let label_color = color_rgba(prop(props, "label_color"), "#8491a6")?;
        let triggered = threshold_triggered(val, props)?;
        let use_prism = is_prism(props)? && !triggered;
        let value_color = threshold_color(val, props, "#f4f7fc")?;
        let glow = {
            let g = float_prop_catch(props, "glow", 0.0);
            if g > 0.0 {
                g
            } else {
                0.0
            }
        };
        let mut label_h: i64 = 0;
        if show_label {
            let a = ((label_size as f64) * 1.45) as i64;
            let b = ((h as f64) * 0.36) as i64;
            let c = label_size + 10;
            label_h = a.max(b.min(c));
            let label_font = str_prop(props, "label_font", DEFAULT_FONT);
            draw_text_block(
                layer,
                (pad, pad, w, i32_of(label_h)?),
                &label,
                &self.font_dir,
                &label_font,
                i32_of(label_size)?,
                TextFill::Rgba(label_color),
                &align,
                "top",
                true,
                6,
                0.0,
            )?;
        }
        let vbox = (
            pad,
            pad + i32_of(label_h)?,
            w,
            i32_of((h as i64 - label_h).max(1))?,
        );
        let decimals = prop(props, "decimals")
            .cloned()
            .unwrap_or(Value::Number(Number::from(1)));
        let text = format_number(val, Some(&decimals), &unit);
        let font = str_prop(props, "font", DEFAULT_NUM_FONT);
        draw_text_styled(
            layer,
            vbox,
            &text,
            &self.font_dir,
            &font,
            i32_of(value_size)?,
            value_color,
            &align,
            "middle",
            true,
            6,
            0.0,
            glow,
            None,
            use_prism,
        )
    }

    pub(super) fn draw_gauge(
        &mut self,
        wd: &Value,
        data: &Value,
        labels: Option<&Value>,
    ) -> Res<Image> {
        let w_i = int_or(get(wd, "w"), 240)?;
        let h_i = int_or(get(wd, "h"), 240)?;
        let w = i32_of(w_i.max(1))?;
        let h = i32_of(h_i.max(1))?;
        let props = props_of(wd);
        let src = str_prop(props, "source", "");
        let raw = data_get(data, &src);
        let val = to_float(raw.as_ref());
        let unit = widget_unit(props, raw.as_ref(), &src)?;
        let label = widget_label(props, &src, labels)?;
        let gmin = float_default_catch(props, "min", 0.0);
        let mut gmax = float_default_catch(props, "max", 100.0);
        if gmax <= gmin {
            gmax = gmin + 100.0;
        }
        let frac = match val {
            None => 0.0,
            Some(v) => clamp_frac((v - gmin) / (gmax - gmin)),
        };
        let thickness = float_default_catch(props, "thickness", 18.0).max(2.0);
        let (start, end) = {
            let sv = prop(props, "start_angle")
                .cloned()
                .unwrap_or(Value::Number(Number::from(135)));
            let ev = prop(props, "end_angle")
                .cloned()
                .unwrap_or(Value::Number(Number::from(405)));
            match (py_float(&sv), py_float(&ev)) {
                (Ok(s), Ok(e)) => (s, e),
                _ => (135.0, 405.0),
            }
        };
        let mut end = end;
        if end <= start {
            end = start + 360.0;
        }
        let sweep = end - start;
        let style_raw = str_prop(props, "style", "arc").trim().to_lowercase();
        let style = if style_raw == "segments" {
            "segments".to_string()
        } else {
            "arc".to_string()
        };
        let glow = {
            let g = float_prop_catch(props, "glow", 0.0);
            if g > 0.0 {
                g
            } else {
                0.0
            }
        };
        let triggered = threshold_triggered(val, props)?;
        let use_prism = is_prism(props)? && !triggered;
        let track = color_rgba(prop(props, "track"), "#1c222f")?;
        let color = threshold_color(val, props, "#00e5ff")?;
        let seg_n: i64 = if style == "segments" {
            int_falsy_catch(props, "segments", 24).clamp(4, 72)
        } else {
            0
        };

        let legend = val.is_some();
        let mut ring: Image;
        if style == "arc" && glow <= 0.0 && !use_prism {
            let mut key = String::new();
            key_s(&mut key, "gauge_ring");
            key_i(&mut key, w as i64);
            key_i(&mut key, h as i64);
            key_s(&mut key, &style);
            key_f(&mut key, start);
            key_f(&mut key, end);
            key_f(&mut key, sweep);
            key_f(&mut key, frac);
            key_i(&mut key, if legend { 1 } else { 0 });
            key_f(&mut key, thickness);
            key_c(&mut key, track);
            key_c(&mut key, color);
            key_i(&mut key, if use_prism { 1 } else { 0 });
            key_f(&mut key, glow);
            key_i(&mut key, seg_n);
            match self.gauge_get(&key) {
                Some(img) => ring = img,
                None => {
                    let scale = (1600i64 / (w.max(h) as i64)).clamp(1, 4);
                    let sw = i32_of((w as i64) * scale)?;
                    let sh = i32_of((h as i64) * scale)?;
                    let mut r = Image::new(Mode::Rgba, sw, sh, Color::rgba(0, 0, 0, 0))?;
                    {
                        let mut rd = r.draw(Ink::Rgba);
                        let pad = 2.0 * scale as f64;
                        let outer =
                            ((sw.min(sh) as f64) / 2.0 - pad).max(4.0 * scale as f64);
                        let bbox = (
                            (sw as f64) / 2.0 - outer,
                            (sh as f64) / 2.0 - outer,
                            (sw as f64) / 2.0 + outer,
                            (sh as f64) / 2.0 + outer,
                        );
                        let thick_i =
                            py_round_int(thickness.min(outer * 1.4) * scale as f64)?.max(1);
                        let thick = u32_of(thick_i)?;
                        rd.arc(bbox, start, end, rgba_color(track), thick)?;
                        if legend && frac > 0.0 {
                            rd.arc(
                                bbox,
                                start,
                                start + sweep * frac,
                                rgba_color(color),
                                thick,
                            )?;
                            let r_mid = outer - thick_i as f64 / 2.0;
                            for ang in [start, start + sweep * frac] {
                                let a = ang.to_radians();
                                let cx_a = (sw as f64) / 2.0 + r_mid * a.cos();
                                let cy_a = (sh as f64) / 2.0 + r_mid * a.sin();
                                let rr = thick_i as f64 / 2.0;
                                rd.ellipse(
                                    (cx_a - rr, cy_a - rr, cx_a + rr, cy_a + rr),
                                    Some(rgba_color(color)),
                                    None,
                                    0,
                                )?;
                            }
                        }
                    }
                    let resized = r.resize(w as u32, h as u32, Resample::Lanczos)?;
                    self.gauge_put(key.clone(), resized.clone());
                    ring = resized;
                }
            }
        } else {
            let scale: i64 = 2;
            let sw = i32_of((w as i64) * scale)?;
            let sh = i32_of((h as i64) * scale)?;
            let pad_px = (((glow * 1.4).ceil() as i64).max(2)) + 2;
            let pad_s = pad_px as f64 * scale as f64;
            let outer = ((sw.min(sh) as f64) / 2.0 - pad_s).max(4.0 * scale as f64);
            let thick_i = py_round_int(
                thickness.min(outer / scale as f64 * 1.4) * scale as f64,
            )?
            .max(1);
            let inner = (outer - thick_i as f64).max(2.0);
            let mut step = 0.0f64;
            let mut gap = 0.0f64;
            let mut active_n: i64 = -1;
            if style == "segments" {
                step = sweep / seg_n as f64;
                gap = (step * 0.34).min((step * 0.24).max(1.6));
                active_n = if val.is_none() || frac <= 0.0 {
                    0
                } else {
                    py_round_int(frac * seg_n as f64)?.max(1)
                };
            }
            let mut tkey = String::new();
            key_s(&mut tkey, "gauge_track");
            key_i(&mut tkey, w as i64);
            key_i(&mut tkey, h as i64);
            key_s(&mut tkey, &style);
            key_f(&mut tkey, start);
            key_f(&mut tkey, end);
            key_f(&mut tkey, thickness);
            key_c(&mut tkey, track);
            key_f(&mut tkey, glow);
            key_i(&mut tkey, seg_n);
            key_i(&mut tkey, active_n);
            key_f(&mut tkey, step);
            key_f(&mut tkey, gap);
            key_f(&mut tkey, inner);
            key_i(&mut tkey, thick_i);
            key_f(&mut tkey, outer);
            match self.gauge_get(&tkey) {
                Some(img) => ring = img,
                None => {
                    let mut track_layer =
                        Image::new(Mode::Rgba, sw, sh, Color::rgba(0, 0, 0, 0))?;
                    {
                        let mut td = track_layer.draw(Ink::Rgba);
                        if style == "segments" {
                            let scx = sw as f64 / 2.0;
                            let scy = sh as f64 / 2.0;
                            for i in 0..seg_n {
                                let a0 = start + i as f64 * step + gap * 0.5;
                                let mut a1 = start + (i + 1) as f64 * step - gap * 0.5;
                                if a1 <= a0 {
                                    a1 = a0 + 0.5;
                                }
                                if i >= active_n {
                                    let poly = sector_poly(scx, scy, outer, inner, a0, a1, 3);
                                    td.polygon(
                                        &poly,
                                        Some(rgba_color(track)),
                                        None,
                                        0,
                                    )?;
                                }
                            }
                        } else {
                            let bbox = (
                                (sw as f64) / 2.0 - outer,
                                (sh as f64) / 2.0 - outer,
                                (sw as f64) / 2.0 + outer,
                                (sh as f64) / 2.0 + outer,
                            );
                            td.arc(bbox, start, end, rgba_color(track), u32_of(thick_i)?)?;
                        }
                    }
                    let resized = track_layer.resize(w as u32, h as u32, Resample::Lanczos)?;
                    self.gauge_put(tkey.clone(), resized.clone());
                    ring = resized;
                }
            }
            let mut akey = String::new();
            key_s(&mut akey, "gauge_act");
            key_i(&mut akey, w as i64);
            key_i(&mut akey, h as i64);
            key_s(&mut akey, &style);
            key_f(&mut akey, start);
            key_f(&mut akey, end);
            key_f(&mut akey, sweep);
            key_f(&mut akey, frac);
            key_i(&mut akey, if legend { 1 } else { 0 });
            key_f(&mut akey, thickness);
            key_f(&mut akey, glow);
            key_c(&mut akey, color);
            key_i(&mut akey, if use_prism { 1 } else { 0 });
            key_i(&mut akey, seg_n);
            key_f(&mut akey, step);
            key_f(&mut akey, gap);
            key_f(&mut akey, inner);
            key_i(&mut akey, thick_i);
            key_f(&mut akey, outer);
            let act = match self.gauge_get(&akey) {
                Some(img) => img,
                None => {
                    let mut active_layer =
                        Image::new(Mode::Rgba, sw, sh, Color::rgba(0, 0, 0, 0))?;
                    if style == "segments" {
                        let mut ad = active_layer.draw(Ink::Rgba);
                        let scx = sw as f64 / 2.0;
                        let scy = sh as f64 / 2.0;
                        for i in 0..seg_n {
                            let a0 = start + i as f64 * step + gap * 0.5;
                            let mut a1 = start + (i + 1) as f64 * step - gap * 0.5;
                            if a1 <= a0 {
                                a1 = a0 + 0.5;
                            }
                            if i < active_n {
                                let poly = sector_poly(scx, scy, outer, inner, a0, a1, 3);
                                let scol = if use_prism {
                                    prism_color_at(
                                        i as f64 / (seg_n - 1).max(1) as f64,
                                        255,
                                    )?
                                } else {
                                    color
                                };
                                ad.polygon(&poly, Some(rgba_color(scol)), None, 0)?;
                            }
                        }
                    } else if legend && frac > 0.0 {
                        let bbox = (
                            (sw as f64) / 2.0 - outer,
                            (sh as f64) / 2.0 - outer,
                            (sw as f64) / 2.0 + outer,
                            (sh as f64) / 2.0 + outer,
                        );
                        let r_mid = outer - thick_i as f64 / 2.0;
                        if use_prism {
                            let mut amask =
                                Image::new(Mode::L, sw, sh, Color::gray(0))?;
                            {
                                let mut amd = amask.draw(Ink::Plain);
                                amd.arc(
                                    bbox,
                                    start,
                                    start + sweep * frac,
                                    Color::gray(255),
                                    u32_of(thick_i)?,
                                )?;
                                for ang in [start, start + sweep * frac] {
                                    let a = ang.to_radians();
                                    let cx_a = (sw as f64) / 2.0 + r_mid * a.cos();
                                    let cy_a = (sh as f64) / 2.0 + r_mid * a.sin();
                                    let rr = thick_i as f64 / 2.0;
                                    amd.ellipse(
                                        (cx_a - rr, cy_a - rr, cx_a + rr, cy_a + rr),
                                        Some(Color::gray(255)),
                                        None,
                                        0,
                                    )?;
                                }
                            }
                            let mut pimg = make_prism_image(sw, sh, "horizontal", 255)?;
                            pimg.putalpha(&amask)?;
                            active_layer = pimg;
                        } else {
                            let mut ad = active_layer.draw(Ink::Rgba);
                            ad.arc(
                                bbox,
                                start,
                                start + sweep * frac,
                                rgba_color(color),
                                u32_of(thick_i)?,
                            )?;
                            for ang in [start, start + sweep * frac] {
                                let a = ang.to_radians();
                                let cx_a = (sw as f64) / 2.0 + r_mid * a.cos();
                                let cy_a = (sh as f64) / 2.0 + r_mid * a.sin();
                                let rr = thick_i as f64 / 2.0;
                                ad.ellipse(
                                    (cx_a - rr, cy_a - rr, cx_a + rr, cy_a + rr),
                                    Some(rgba_color(color)),
                                    None,
                                    0,
                                )?;
                            }
                        }
                    }
                    let resized = active_layer.resize(w as u32, h as u32, Resample::Lanczos)?;
                    self.gauge_put(akey.clone(), resized.clone());
                    resized
                }
            };
            if glow > 0.0 && legend && frac > 0.0 {
                let rad = (glow * 0.85).max(1.0);
                let gl = gaussian_blur(&act, rad, rad)?;
                ring.alpha_composite(&gl, (0, 0))?;
            }
            ring.alpha_composite(&act, (0, 0))?;
        }

        // Chu trong vong
        let cx = w as f64 / 2.0;
        let cy = h as f64 / 2.0;
        let r_px = w.min(h) as f64 / 2.0;
        let show_value = prop_bool_default(props, "show_value", true);
        let show_label = prop_bool_default(props, "show_label", true) && !label.is_empty();
        let value_size_i = int_falsy(props, "value_size", 0)?;
        let value_size = if value_size_i <= 0 {
            (12.0f64).max(r_px * 0.58) as i64
        } else {
            value_size_i
        };
        let value_color = if use_prism {
            [244u8, 247, 252, 255]
        } else {
            threshold_color(val, props, "#f4f7fc")?
        };
        let decimals = prop(props, "decimals")
            .cloned()
            .unwrap_or(Value::Number(Number::from(0)));
        let text = format_number(val, Some(&decimals), &unit);
        if show_value {
            let vb = if show_label {
                (
                    (cx - r_px * 0.66) as i32,
                    (cy - r_px * 0.44) as i32,
                    (r_px * 1.32) as i32,
                    (r_px * 0.68) as i32,
                )
            } else {
                (
                    (cx - r_px * 0.68) as i32,
                    (cy - r_px * 0.46) as i32,
                    (r_px * 1.36) as i32,
                    (r_px * 0.92) as i32,
                )
            };
            let font = str_prop(props, "font", DEFAULT_NUM_FONT);
            draw_text_block(
                &mut ring,
                vb,
                &text,
                &self.font_dir,
                &font,
                i32_of(value_size)?,
                TextFill::Rgba(value_color),
                "center",
                "middle",
                true,
                8,
                0.0,
            )?;
        }
        if show_label {
            let lb = (
                (cx - r_px * 0.64) as i32,
                (cy + r_px * 0.28) as i32,
                (r_px * 1.28) as i32,
                (16.0f64.max(r_px * 0.22)) as i32,
            );
            let label_font = str_prop(props, "label_font", DEFAULT_FONT);
            let label_size = 10i64.max((r_px * 0.14) as i64);
            let lcol = color_rgba(prop(props, "label_color"), "#8491a6")?;
            draw_text_block(
                &mut ring,
                lb,
                &label,
                &self.font_dir,
                &label_font,
                i32_of(label_size)?,
                TextFill::Rgba(lcol),
                "center",
                "middle",
                true,
                8,
                0.0,
            )?;
        }
        Ok(ring)
    }

    pub(super) fn draw_bar(
        &self,
        layer: &mut Image,
        wd: &Value,
        data: &Value,
        labels: Option<&Value>,
    ) -> Res<()> {
        let w = layer.width() as i64;
        let h = layer.height() as i64;
        let props = props_of(wd);
        let src = str_prop(props, "source", "");
        let raw = data_get(data, &src);
        let val = to_float(raw.as_ref());
        let unit = widget_unit(props, raw.as_ref(), &src)?;
        let label = widget_label(props, &src, labels)?;
        let bmin = float_default_catch(props, "min", 0.0);
        let mut bmax = float_default_catch(props, "max", 100.0);
        if bmax <= bmin {
            bmax = bmin + 100.0;
        }
        let frac = match val {
            None => 0.0,
            Some(v) => clamp_frac((v - bmin) / (bmax - bmin)),
        };
        let show_label = prop_bool_default(props, "show_label", true) && !label.is_empty();
        let show_value = prop_bool_default(props, "show_value", true);
        let label_size = int_falsy(props, "label_size", 14)?;
        let value_size = int_falsy(props, "value_size", 20)?;
        let vertical = str_prop(props, "direction", "horizontal").to_lowercase() == "vertical";
        let triggered = threshold_triggered(val, props)?;
        let use_prism = is_prism(props)? && !triggered;
        let mut row_h: i64 = 0;
        if show_label || show_value {
            row_h = ((label_size.max(value_size) as f64) * 1.35) as i64 + 4;
            row_h = row_h.min(1i64.max(((h as f64) * 0.55) as i64));
            let txt_color = if use_prism {
                [244u8, 247, 252, 255]
            } else {
                threshold_color(val, props, "#f4f7fc")?
            };
            if show_label {
                let lw_box = if show_value {
                    ((w as f64) * 0.60) as i64
                } else {
                    w
                };
                let label_font = str_prop(props, "label_font", DEFAULT_FONT);
                let lcol = color_rgba(prop(props, "label_color"), "#8491a6")?;
                draw_text_block(
                    layer,
                    (0, 0, i32_of(lw_box)?, i32_of(row_h)?),
                    &label,
                    &self.font_dir,
                    &label_font,
                    i32_of(label_size)?,
                    TextFill::Rgba(lcol),
                    "left",
                    "middle",
                    true,
                    6,
                    0.0,
                )?;
            }
            if show_value {
                let decimals = prop(props, "decimals")
                    .cloned()
                    .unwrap_or(Value::Number(Number::from(0)));
                let text = format_number(val, Some(&decimals), &unit);
                let vx = if show_label {
                    ((w as f64) * 0.62) as i64
                } else {
                    0
                };
                let font = str_prop(props, "font", DEFAULT_NUM_FONT);
                draw_text_block(
                    layer,
                    (i32_of(vx)?, 0, i32_of((w - vx).max(1))?, i32_of(row_h)?),
                    &text,
                    &self.font_dir,
                    &font,
                    i32_of(value_size)?,
                    TextFill::Rgba(txt_color),
                    "right",
                    "middle",
                    true,
                    6,
                    0.0,
                )?;
            }
        }
        let track = color_rgba(prop(props, "track"), "#1c222f")?;
        let color = threshold_color(val, props, "#00e5ff")?;
        let radius = int_default(props, "radius", 8)?.max(0);
        let style_raw = str_prop(props, "style", "solid").trim().to_lowercase();
        let style = if style_raw == "segments" {
            "segments".to_string()
        } else {
            "solid".to_string()
        };
        let skew = match prop(props, "skew") {
            Some(v) if truthy(v) => py_int(v).unwrap_or(0),
            _ => 0,
        };
        let thick = match prop(props, "thickness") {
            Some(v) if truthy(v) => py_float(v).unwrap_or(0.0),
            _ => 0.0,
        };

        if style == "solid" && skew == 0 && !use_prism {
            if vertical {
                let top = row_h;
                let bh = (h - top).max(1);
                let bw0 = if thick > 0.0 { thick.trunc() as i64 } else { w };
                let bw = bw0.max(2).min(w);
                let bx = (w - bw).div_euclid(2);
                let rr = radius.min(bw / 2).min(bh / 2).max(0);
                {
                    let mut d = layer.draw(Ink::Rgba);
                    d.rounded_rectangle(
                        (bx as f64, top as f64, (bx + bw) as f64, (top + bh) as f64),
                        rr as f64,
                        Some(rgba_color(track)),
                        None,
                        0,
                        None,
                    )?;
                }
                let fh = py_round_int(bh as f64 * frac)?.max(0).min(bh);
                if fh > 0 {
                    let mut d = layer.draw(Ink::Rgba);
                    d.rounded_rectangle(
                        (
                            bx as f64,
                            (top + bh - fh) as f64,
                            (bx + bw) as f64,
                            (top + bh) as f64,
                        ),
                        rr.min(fh / 2) as f64,
                        Some(rgba_color(color)),
                        None,
                        0,
                        None,
                    )?;
                }
            } else {
                let by0 = row_h;
                let bh = (h - by0).max(1);
                let bar_h0 = if thick > 0.0 { thick.trunc() as i64 } else { bh };
                let bar_h = bar_h0.max(2).min(bh);
                let by = by0 + (bh - bar_h).div_euclid(2);
                let rr = radius.min(bar_h / 2).min(w / 2).max(0);
                {
                    let mut d = layer.draw(Ink::Rgba);
                    d.rounded_rectangle(
                        (0.0, by as f64, (w - 1) as f64, (by + bar_h) as f64),
                        rr as f64,
                        Some(rgba_color(track)),
                        None,
                        0,
                        None,
                    )?;
                }
                let fw = py_round_int(w as f64 * frac)?.max(0).min(w);
                if fw > 0 {
                    let rrf = rr.min(fw / 2).min(bar_h / 2).max(0);
                    let mut d = layer.draw(Ink::Rgba);
                    d.rounded_rectangle(
                        (0.0, by as f64, (fw - 1) as f64, (by + bar_h) as f64),
                        rrf as f64,
                        Some(rgba_color(color)),
                        None,
                        0,
                        None,
                    )?;
                }
            }
            return Ok(());
        }

        if vertical {
            let top = row_h;
            let bh = (h - top).max(1);
            let bw0 = if thick > 0.0 { thick.trunc() as i64 } else { w };
            let bw = bw0.max(2).min(w);
            let bx = (w - bw).div_euclid(2);
            if style == "segments" {
                let seg_n = int_falsy_catch(props, "segments", 16).clamp(2, 60);
                let gap = 2i64.max(4i64.min(bh.div_euclid((seg_n * 4).max(1))));
                let seg_h = 1.0f64.max((bh - gap * (seg_n - 1)) as f64 / seg_n as f64);
                let active_n = if val.is_none() || frac <= 0.0 {
                    0
                } else {
                    py_round_int(frac * seg_n as f64)?.max(1)
                };
                let mut d = layer.draw(Ink::Rgba);
                for i in 0..seg_n {
                    let sy1 = top as f64 + bh as f64 - i as f64 * (seg_h + gap as f64);
                    let sy0 = sy1 - seg_h;
                    let scol = if i < active_n {
                        if use_prism {
                            prism_color_at(i as f64 / (seg_n - 1).max(1) as f64, 255)?
                        } else {
                            color
                        }
                    } else {
                        track
                    };
                    let rr = radius
                        .min(bw / 2)
                        .min((seg_h / 2.0).floor() as i64)
                        .max(0);
                    d.rounded_rectangle(
                        (bx as f64, sy0, (bx + bw) as f64, sy1),
                        rr as f64,
                        Some(rgba_color(scol)),
                        None,
                        0,
                        None,
                    )?;
                }
            } else {
                let rr = radius.min(bw / 2).min(bh / 2).max(0);
                {
                    let mut d = layer.draw(Ink::Rgba);
                    d.rounded_rectangle(
                        (bx as f64, top as f64, (bx + bw) as f64, (top + bh) as f64),
                        rr as f64,
                        Some(rgba_color(track)),
                        None,
                        0,
                        None,
                    )?;
                }
                let fh = py_round_int(bh as f64 * frac)?.max(0);
                if fh > 0 {
                    if use_prism {
                        let mut fmask =
                            Image::new(Mode::L, w as i32, h as i32, Color::gray(0))?;
                        {
                            let mut md = fmask.draw(Ink::Plain);
                            md.rounded_rectangle(
                                (
                                    bx as f64,
                                    (top + bh - fh) as f64,
                                    (bx + bw) as f64,
                                    (top + bh) as f64,
                                ),
                                rr.min(fh / 2) as f64,
                                Some(Color::gray(255)),
                                None,
                                0,
                                None,
                            )?;
                        }
                        let pgrad = make_prism_image(bw as i32, bh as i32, "vertical", 255)?;
                        let mut pimg =
                            Image::new(Mode::Rgba, w as i32, h as i32, Color::rgba(0, 0, 0, 0))?;
                        pimg.paste(
                            PasteSrc::Image(&pgrad),
                            PBox::xy(bx as i32, top as i32, pgrad.width(), pgrad.height()),
                            None,
                        )?;
                        pimg.putalpha(&fmask)?;
                        layer.alpha_composite(&pimg, (0, 0))?;
                    } else {
                        let mut d = layer.draw(Ink::Rgba);
                        d.rounded_rectangle(
                            (
                                bx as f64,
                                (top + bh - fh) as f64,
                                (bx + bw) as f64,
                                (top + bh) as f64,
                            ),
                            rr.min(fh / 2) as f64,
                            Some(rgba_color(color)),
                            None,
                            0,
                            None,
                        )?;
                    }
                }
            }
            return Ok(());
        }

        // Thanh ngang (segments / skew / prism)
        let by0 = row_h;
        let bh = (h - by0).max(1);
        let bar_h0 = if thick > 0.0 { thick.trunc() as i64 } else { bh };
        let bar_h = bar_h0.max(2).min(bh);
        let by = by0 + (bh - bar_h).div_euclid(2);
        let max_s = bar_h.min(w / 4).max(0);
        let s = skew.clamp(-max_s, max_s);
        if style == "segments" {
            let seg_n = int_falsy_catch(props, "segments", 16).clamp(2, 60);
            let span = (seg_n * 2).max(w - 1 - s.abs());
            let gap = 2i64.max(4i64.min(span.div_euclid((seg_n * 4).max(1))));
            let seg_w = 1.0f64.max((span - gap * (seg_n - 1)) as f64 / seg_n as f64);
            let active_n = if val.is_none() || frac <= 0.0 {
                0
            } else {
                py_round_int(frac * seg_n as f64)?.max(1)
            };
            let mut d = layer.draw(Ink::Rgba);
            for i in 0..seg_n {
                let sx0 = i as f64 * (seg_w + gap as f64);
                let sx1 = sx0 + seg_w + s.abs() as f64;
                let scol = if i < active_n {
                    if use_prism {
                        prism_color_at(i as f64 / (seg_n - 1).max(1) as f64, 255)?
                    } else {
                        color
                    }
                } else {
                    track
                };
                if s != 0 {
                    let poly = skew_box_poly(sx0, by as f64, sx1, (by + bar_h) as f64, s);
                    d.polygon(&poly, Some(rgba_color(scol)), None, 0)?;
                } else {
                    let rr = radius
                        .min((seg_w / 3.0).floor() as i64)
                        .min(bar_h / 3)
                        .max(0);
                    d.rounded_rectangle(
                        (sx0, by as f64, sx0 + seg_w, (by + bar_h) as f64),
                        rr as f64,
                        Some(rgba_color(scol)),
                        None,
                        0,
                        None,
                    )?;
                }
            }
            return Ok(());
        }
        if s != 0 {
            {
                let mut d = layer.draw(Ink::Rgba);
                let poly = skew_box_poly(
                    0.0,
                    by as f64,
                    (w - 1) as f64,
                    (by + bar_h) as f64,
                    s,
                );
                d.polygon(&poly, Some(rgba_color(track)), None, 0)?;
            }
            if frac > 0.0 {
                let span = 1i64.max(w - 1 - s.abs());
                let fx1 = (w - 1)
                    .min((s.abs() + 1).max(py_round_int(span as f64 * frac)? + s.abs()));
                let fpoly = skew_box_poly(0.0, by as f64, fx1 as f64, (by + bar_h) as f64, s);
                if use_prism {
                    let mut fmask =
                        Image::new(Mode::L, w as i32, h as i32, Color::gray(0))?;
                    {
                        let mut md = fmask.draw(Ink::Plain);
                        md.polygon(&fpoly, Some(Color::gray(255)), None, 0)?;
                    }
                    let pgrad =
                        make_prism_image(w as i32, (bar_h + 1) as i32, "horizontal", 255)?;
                    let mut pimg =
                        Image::new(Mode::Rgba, w as i32, h as i32, Color::rgba(0, 0, 0, 0))?;
                    pimg.paste(
                        PasteSrc::Image(&pgrad),
                        PBox::xy(0, by as i32, pgrad.width(), pgrad.height()),
                        None,
                    )?;
                    pimg.putalpha(&fmask)?;
                    layer.alpha_composite(&pimg, (0, 0))?;
                } else {
                    let mut d = layer.draw(Ink::Rgba);
                    d.polygon(&fpoly, Some(rgba_color(color)), None, 0)?;
                }
            }
        } else {
            let rr = radius.min(bar_h / 2).min(w / 2).max(0);
            {
                let mut d = layer.draw(Ink::Rgba);
                d.rounded_rectangle(
                    (0.0, by as f64, (w - 1) as f64, (by + bar_h) as f64),
                    rr as f64,
                    Some(rgba_color(track)),
                    None,
                    0,
                    None,
                )?;
            }
            let fw = py_round_int(w as f64 * frac)?.max(0);
            if fw > 0 {
                let mut fmask = Image::new(Mode::L, w as i32, h as i32, Color::gray(0))?;
                {
                    let mut md = fmask.draw(Ink::Plain);
                    md.rounded_rectangle(
                        (0.0, by as f64, (fw - 1) as f64, (by + bar_h) as f64),
                        rr.min(fw / 2).min(bar_h / 2) as f64,
                        Some(Color::gray(255)),
                        None,
                        0,
                        None,
                    )?;
                }
                let pgrad =
                    make_prism_image(w as i32, (bar_h + 1) as i32, "horizontal", 255)?;
                let mut pimg =
                    Image::new(Mode::Rgba, w as i32, h as i32, Color::rgba(0, 0, 0, 0))?;
                pimg.paste(
                    PasteSrc::Image(&pgrad),
                    PBox::xy(0, by as i32, pgrad.width(), pgrad.height()),
                    None,
                )?;
                pimg.putalpha(&fmask)?;
                layer.alpha_composite(&pimg, (0, 0))?;
            }
        }
        Ok(())
    }

    pub(super) fn draw_graph(
        &self,
        layer: &mut Image,
        wd: &Value,
        data: &Value,
        history: Option<&History>,
        labels: Option<&Value>,
    ) -> Res<()> {
        let w = layer.width() as i64;
        let h = layer.height() as i64;
        let props = props_of(wd);
        let src = str_prop(props, "source", "");
        let raw = data_get(data, &src);
        let val = to_float(raw.as_ref());
        let unit = widget_unit(props, raw.as_ref(), &src)?;
        let label = widget_label(props, &src, labels)?;
        let label_size = int_falsy(props, "label_size", 14)?;
        let value_size = int_falsy(props, "value_size", 18)?;
        let show_label = prop_bool_default(props, "show_label", true) && !label.is_empty();
        let show_value = prop_bool_default(props, "show_value", true);
        let mut row_h: i64 = 0;
        if show_label || show_value {
            row_h = ((label_size.max(value_size) as f64) * 1.35) as i64 + 4;
            row_h = row_h.min(1i64.max(((h as f64) * 0.4) as i64));
            if show_label {
                let lw_box = if show_value {
                    ((w as f64) * 0.60) as i64
                } else {
                    w
                };
                let label_font = str_prop(props, "label_font", DEFAULT_FONT);
                let lcol = color_rgba(prop(props, "label_color"), "#8491a6")?;
                draw_text_block(
                    layer,
                    (0, 0, i32_of(lw_box)?, i32_of(row_h)?),
                    &label,
                    &self.font_dir,
                    &label_font,
                    i32_of(label_size)?,
                    TextFill::Rgba(lcol),
                    "left",
                    "middle",
                    true,
                    6,
                    0.0,
                )?;
            }
            if show_value {
                let decimals = prop(props, "decimals")
                    .cloned()
                    .unwrap_or(Value::Number(Number::from(1)));
                let text = format_number(val, Some(&decimals), &unit);
                let vx = if show_label {
                    ((w as f64) * 0.62) as i64
                } else {
                    0
                };
                let font = str_prop(props, "font", DEFAULT_NUM_FONT);
                let vcol = threshold_color(val, props, "#f4f7fc")?;
                draw_text_block(
                    layer,
                    (i32_of(vx)?, 0, i32_of((w - vx).max(1))?, i32_of(row_h)?),
                    &text,
                    &self.font_dir,
                    &font,
                    i32_of(value_size)?,
                    TextFill::Rgba(vcol),
                    "right",
                    "middle",
                    true,
                    6,
                    0.0,
                )?;
            }
        }
        let mut vals: Vec<Value> = match history {
            Some(hist) => hist.values(&src),
            None => Vec::new(),
        };
        let seconds: i64 = match prop(props, "seconds") {
            Some(v) if truthy(v) => match py_int(v) {
                Ok(n) => n.max(2).min(600),
                Err(_) => 60,
            },
            _ => 60,
        };
        if seconds > 0 {
            let keep = seconds as usize;
            if vals.len() > keep {
                vals = vals.split_off(vals.len() - keep);
            }
        }
        let finite = |v: &Value| -> Option<f64> {
            match v {
                Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
                _ => None,
            }
        };
        let nums: Vec<f64> = vals.iter().filter_map(finite).collect();
        let (mut lo, mut hi): (f64, f64);
        let auto_range = prop_bool_default(props, "auto_range", true);
        if auto_range {
            if let (Some(mn), Some(mx)) = (
                nums.iter().cloned().fold(None::<f64>, |a, b| Some(match a {
                    Some(x) => x.min(b),
                    None => b,
                })),
                nums.iter().cloned().fold(None::<f64>, |a, b| Some(match a {
                    Some(x) => x.max(b),
                    None => b,
                })),
            ) {
                lo = mn;
                hi = mx;
                let pad = if hi - lo < 1e-6 {
                    1.0f64.max(hi.abs() * 0.1)
                } else {
                    (hi - lo) * 0.1
                };
                lo -= pad;
                hi += pad;
            } else {
                lo = 0.0;
                hi = 100.0;
            }
        } else {
            let mv = prop(props, "min")
                .cloned()
                .unwrap_or(Value::Number(Number::from(0)));
            let xv = prop(props, "max")
                .cloned()
                .unwrap_or(Value::Number(Number::from(100)));
            match (py_float(&mv), py_float(&xv)) {
                (Ok(a), Ok(b)) => {
                    lo = a;
                    hi = b;
                }
                _ => {
                    lo = 0.0;
                    hi = 100.0;
                }
            }
            if hi <= lo {
                hi = lo + 1.0;
            }
        }
        let left = 2i64;
        let right = (left + 1).max(w - 2);
        let top = row_h + 2;
        let bottom = (top + 1).max(h - 2);
        let pw = (right - left).max(1);
        let ph = (bottom - top).max(1);
        let grid_on = prop_bool_default(props, "grid", true);
        if grid_on {
            let mut d = layer.draw(Ink::Rgba);
            let grid_col = Color::rgba(62, 73, 94, 70);
            for i in 1..4i64 {
                let gy = top + ((ph as f64 * i as f64 / 4.0) as i64);
                d.line(
                    &[(left as f64, gy as f64), (right as f64, gy as f64)],
                    grid_col,
                    1,
                    None,
                )?;
            }
        }
        if vals.is_empty() {
            draw_text_block(
                layer,
                (
                    i32_of(left)?,
                    i32_of(top)?,
                    i32_of(pw)?,
                    i32_of(ph)?,
                ),
                "Chưa có dữ liệu",
                &self.font_dir,
                DEFAULT_FONT,
                16,
                TextFill::Rgba([132, 145, 166, 255]),
                "center",
                "middle",
                true,
                6,
                0.0,
            )?;
            return Ok(());
        }
        let n = vals.len() as i64;
        let total_slots = seconds.max(n);
        let mut points: Vec<Option<(f64, f64)>> = Vec::with_capacity(vals.len());
        for (i, v) in vals.iter().enumerate() {
            match finite(v) {
                None => points.push(None),
                Some(v) => {
                    let x = left as f64
                        + ((total_slots - n + i as i64) as f64
                            / (total_slots - 1).max(1) as f64)
                            * pw as f64;
                    let y = bottom as f64 - ((v - lo) / (hi - lo)) * ph as f64;
                    let y = y.min(bottom as f64).max(top as f64);
                    points.push(Some((x, y)));
                }
            }
        }
        let color = threshold_color(val, props, "#00e5ff")?;
        if prop_bool_default(props, "fill", true) {
            let fa = int_default_catch(props, "fill_alpha", 60).clamp(0, 255) as u8;
            let fill_col = Color::rgba(color[0], color[1], color[2], fa);
            let mut seg: Vec<(f64, f64)> = Vec::new();
            for idx in 0..=points.len() {
                let p = if idx < points.len() {
                    points[idx]
                } else {
                    None
                };
                match p {
                    None => {
                        if seg.len() >= 2 {
                            let mut poly: Vec<(f64, f64)> = Vec::new();
                            poly.push((seg[0].0, bottom as f64));
                            poly.extend_from_slice(&seg);
                            poly.push((seg[seg.len() - 1].0, bottom as f64));
                            let mut d = layer.draw(Ink::Rgba);
                            d.polygon(&poly, Some(fill_col), None, 0)?;
                        }
                        seg.clear();
                    }
                    Some(pt) => seg.push(pt),
                }
            }
        }
        let lw = int_default(props, "line_width", 3)?.max(1);
        let glow = int_falsy(props, "glow", 0)?.max(0);
        if glow > 0 {
            let mut glow_layer = Image::new(Mode::Rgba, w as i32, h as i32, Color::rgba(0, 0, 0, 0))?;
            {
                let mut gd = glow_layer.draw(Ink::Rgba);
                let glow_col = Color::rgba(color[0], color[1], color[2], 190);
                let gw = u32_of(lw + glow)?;
                let mut seg: Vec<(f64, f64)> = Vec::new();
                for idx in 0..=points.len() {
                    let p = if idx < points.len() {
                        points[idx]
                    } else {
                        None
                    };
                    match p {
                        None => {
                            if seg.len() >= 2 {
                                gd.line(&seg, glow_col, gw, Some(Joint::Curve))?;
                            } else if seg.len() == 1 {
                                let (px, py) = seg[0];
                                let r = (lw + glow / 2) as f64;
                                gd.ellipse(
                                    (px - r, py - r, px + r, py + r),
                                    Some(glow_col),
                                    None,
                                    0,
                                )?;
                            }
                            seg.clear();
                        }
                        Some(pt) => seg.push(pt),
                    }
                }
            }
            let rad = 1.5f64.max(glow as f64 * 0.9);
            let blurred = gaussian_blur(&glow_layer, rad, rad)?;
            layer.alpha_composite(&blurred, (0, 0))?;
        }
        {
            let mut d = layer.draw(Ink::Rgba);
            let lwu = u32_of(lw)?;
            let mut seg: Vec<(f64, f64)> = Vec::new();
            for idx in 0..=points.len() {
                let p = if idx < points.len() {
                    points[idx]
                } else {
                    None
                };
                match p {
                    None => {
                        if seg.len() >= 2 {
                            d.line(&seg, rgba_color(color), lwu, Some(Joint::Curve))?;
                        } else if seg.len() == 1 {
                            let (px, py) = seg[0];
                            let r = lw as f64;
                            d.ellipse(
                                (px - r, py - r, px + r, py + r),
                                Some(rgba_color(color)),
                                None,
                                0,
                            )?;
                        }
                        seg.clear();
                    }
                    Some(pt) => seg.push(pt),
                }
            }
        }
        Ok(())
    }

    pub(super) fn draw_clock(&self, layer: &mut Image, wd: &Value, t: f64) -> Res<()> {
        let w = layer.width() as i32;
        let h = layer.height() as i32;
        let props = props_of(wd);
        let label = str_prop(props, "label", "");
        let show_label = prop_bool_default(props, "show_label", false) && !label.is_empty();
        let align = str_prop(props, "align", "left");
        let valign = str_prop(props, "valign", "middle");
        let label_size = int_falsy(props, "label_size", 14)?;
        let size = int_falsy(props, "size", 64)?;
        let mut label_h: i64 = 0;
        if show_label {
            label_h = (h as i64).min((((label_size as f64) * 1.4) as i64).max(16));
            let label_font = str_prop(props, "label_font", DEFAULT_FONT);
            let lcol = color_rgba(prop(props, "label_color"), "#8491a6")?;
            draw_text_block(
                layer,
                (0, 0, w, i32_of(label_h)?),
                &label,
                &self.font_dir,
                &label_font,
                i32_of(label_size)?,
                TextFill::Rgba(lcol),
                &align,
                "top",
                true,
                6,
                0.0,
            )?;
        }
        let text = self.clock_text(wd, t);
        let font = str_prop(props, "font", DEFAULT_NUM_FONT);
        let col = color_rgba(prop(props, "color"), "#f4f7fc")?;
        draw_text_block(
            layer,
            (
                0,
                i32_of(label_h)?,
                w,
                i32_of(((h as i64) - label_h).max(1))?,
            ),
            &text,
            &self.font_dir,
            &font,
            i32_of(size)?,
            TextFill::Rgba(col),
            &align,
            &valign,
            true,
            6,
            0.0,
        )
    }

    pub(super) fn draw_image_widget(
        &mut self,
        layer: &mut Image,
        wd: &Value,
        t: f64,
    ) -> Res<()> {
        let w = layer.width() as i32;
        let h = layer.height() as i32;
        let props = props_of(wd);
        let path_val = prop(props, "path")
            .filter(|v| truthy(v))
            .or_else(|| prop(props, "file").filter(|v| truthy(v)))
            .or_else(|| prop(props, "value").filter(|v| truthy(v)));
        let path = match resolve_path(&self.base_dir, path_val) {
            Some(p) => p,
            None => return Ok(()),
        };
        let fit = str_prop(props, "fit", "contain");
        let opacity = int_default_catch(props, "opacity", 100).clamp(0, 100);
        let radius = int_falsy(props, "radius", 0)?.max(0);
        let frame: Image = {
            let media = match self.load_media(&path) {
                Some(m) => m,
                None => return Ok(()),
            };
            if media.frames.is_empty() {
                return Ok(());
            }
            let idx = if media.frames.len() > 1 {
                gif_frame_index(media, t)?
            } else {
                0
            };
            let Some(frame) = media.frames.get(idx) else {
                return Ok(());
            };
            fit_rgba(frame, w, h, &fit)?
        };
        let mut im = frame;
        if opacity < 100 {
            let a = im.getchannel(3)?;
            let mut table = vec![0u8; 256];
            for v in 0..256usize {
                let out = (v as f64 * opacity as f64 / 100.0).trunc() as i64;
                table[v] = out.clamp(0, 255) as u8;
            }
            let a2 = a.point(&table)?;
            im.putalpha(&a2)?;
        }
        if radius > 0 {
            let mut mask = Image::new(Mode::L, w, h, Color::gray(0))?;
            {
                let mut md = mask.draw(Ink::Plain);
                let rr = radius.min((w / 2) as i64).min((h / 2) as i64);
                md.rounded_rectangle(
                    (0.0, 0.0, (w - 1) as f64, (h - 1) as f64),
                    rr as f64,
                    Some(Color::gray(255)),
                    None,
                    0,
                    None,
                )?;
            }
            let ima = im.getchannel(3)?;
            let mult = chops::multiply(&ima, &mask)?;
            im.putalpha(&mult)?;
        }
        layer.alpha_composite(&im, (0, 0))?;
        Ok(())
    }

    pub(super) fn draw_widget(
        &mut self,
        canvas: &mut Image,
        wd: &Value,
        data: &Value,
        history: Option<&History>,
        t: f64,
        overlay: bool,
        labels: Option<&Value>,
    ) -> Res<()> {
        let owned: Value;
        let wd_ref: &Value = if is_stale_quota(wd, data) {
            owned = mark_stale(wd, labels)?;
            &owned
        } else {
            wd
        };
        let wtype = match get(wd_ref, "type") {
            Some(v) if truthy(v) => py_str(v),
            _ => String::new(),
        };
        let x_i = wd_int(wd_ref, "x", 0)?;
        let y_i = wd_int(wd_ref, "y", 0)?;
        let w_i = wd_int(wd_ref, "w", 1)?.max(1);
        let h_i = wd_int(wd_ref, "h", 1)?.max(1);
        let w = i32_of(w_i)?;
        let h = i32_of(h_i)?;
        let props = props_of(wd_ref);
        if wtype == "gauge" {
            let im = self.draw_gauge(wd_ref, data, labels)?;
            composite_clipped(canvas, &im, x_i, y_i)?;
            return Ok(());
        }
        if wtype == "rect" {
            let blur = {
                let v = prop(props, "blur").cloned();
                match v {
                    Some(ref b) if truthy(b) => py_float(b).unwrap_or(0.0),
                    _ => 0.0,
                }
            };
            if blur > 0.0 && !overlay {
                let x0 = x_i.max(0);
                let y0 = y_i.max(0);
                let x1 = (canvas.width() as i64).min(x_i + w_i);
                let y1 = (canvas.height() as i64).min(y_i + h_i);
                if x1 > x0 && y1 > y0 {
                    let crop = canvas.crop(x0 as i32, y0 as i32, x1 as i32, y1 as i32)?;
                    let blurred = gaussian_blur(&crop, blur, blur)?;
                    let cw = (x1 - x0) as i32;
                    let ch = (y1 - y0) as i32;
                    let mut mask = Image::new(Mode::L, cw, ch, Color::gray(0))?;
                    let rad = int_falsy(props, "radius", 0)?.max(0);
                    let rr = rad.min(cw as i64 / 2).min(ch as i64 / 2);
                    {
                        let mut md = mask.draw(Ink::Plain);
                        md.rounded_rectangle(
                            (0.0, 0.0, (cw - 1) as f64, (ch - 1) as f64),
                            rr as f64,
                            Some(Color::gray(255)),
                            None,
                            0,
                            None,
                        )?;
                    }
                    let mut blur_img = blurred;
                    blur_img.putalpha(&mask)?;
                    canvas.alpha_composite(&blur_img, (x0 as i32, y0 as i32))?;
                }
            }
            let idx = get_rect_layer_index(&mut self.rect_cache, w, h, props)?;
            let (r_img, r_pad) = &self.rect_cache[idx].1;
            composite_clipped(canvas, r_img, x_i - *r_pad as i64, y_i - *r_pad as i64)?;
            return Ok(());
        }
        if wtype == "value" {
            let vglow = {
                let g = float_prop_catch(props, "glow", 0.0);
                if g > 0.0 {
                    g
                } else {
                    0.0
                }
            };
            let vpad = if vglow > 0.0 {
                (vglow * 2.0).ceil() as i64
            } else {
                0
            };
            let mut layer =
                Image::new(Mode::Rgba, w + 2 * i32_of(vpad)?, h + 2 * i32_of(vpad)?, Color::rgba(0, 0, 0, 0))?;
            self.draw_value(&mut layer, wd_ref, data, labels, i32_of(vpad)?)?;
            composite_clipped(canvas, &layer, x_i - vpad, y_i - vpad)?;
            return Ok(());
        }
        if wtype == "bar" {
            let mut layer = Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?;
            self.draw_bar(&mut layer, wd_ref, data, labels)?;
            composite_clipped(canvas, &layer, x_i, y_i)?;
            return Ok(());
        }
        if wtype == "graph" {
            let mut layer = Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?;
            self.draw_graph(&mut layer, wd_ref, data, history, labels)?;
            composite_clipped(canvas, &layer, x_i, y_i)?;
            return Ok(());
        }
        if wtype == "clock" {
            let mut layer = Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?;
            self.draw_clock(&mut layer, wd_ref, t)?;
            composite_clipped(canvas, &layer, x_i, y_i)?;
            return Ok(());
        }
        if wtype == "image" {
            let mut layer = Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?;
            self.draw_image_widget(&mut layer, wd_ref, t)?;
            composite_clipped(canvas, &layer, x_i, y_i)?;
            return Ok(());
        }
        // text
        let tglow = {
            let g = float_prop_catch(props, "glow", 0.0);
            if g > 0.0 {
                g
            } else {
                0.0
            }
        };
        let tls = float_prop_catch(props, "letter_spacing", 0.0);
        let tpad = if tglow > 0.0 {
            (tglow * 2.0).ceil() as i64
        } else {
            0
        };
        let mut layer =
            Image::new(Mode::Rgba, w + 2 * i32_of(tpad)?, h + 2 * i32_of(tpad)?, Color::rgba(0, 0, 0, 0))?;
        let tcol = color_rgba(prop(props, "color"), "#f4f7fc")?;
        let gc_raw = str_prop(props, "glow_color", "");
        let gc_raw = strip(&gc_raw).to_string();
        let gcol = if !gc_raw.is_empty() {
            Some(color_rgba(
                Some(&Value::String(gc_raw)),
                "#f4f7fc",
            )?)
        } else {
            None
        };
        let text_str = str_prop(props, "text", "");
        let font_name = str_prop(props, "font", DEFAULT_FONT);
        let size = int_falsy(props, "size", 32)?;
        let align = str_prop(props, "align", "left");
        let valign = str_prop(props, "valign", "middle");
        let prism = is_prism_str(prop(props, "color"));
        draw_text_styled(
            &mut layer,
            (i32_of(tpad)?, i32_of(tpad)?, w, h),
            &text_str,
            &self.font_dir,
            &font_name,
            i32_of(size)?,
            tcol,
            &align,
            &valign,
            true,
            6,
            tls,
            tglow,
            gcol,
            prism,
        )?;
        composite_clipped(canvas, &layer, x_i - tpad, y_i - tpad)?;
        Ok(())
    }
}
