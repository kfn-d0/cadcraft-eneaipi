//! Import colour overrides from compressed CTB tables. Format observations from
//! synthetic tables generated with the documented ezdxf.addons.acadctb API.
use std::io::Read;

use cadcraft_color::Rgb;
use cadcraft_doc::{MAX_TABLE_FILE, PlotStyleTable};
use flate2::read::ZlibDecoder;

pub(super) fn read(bytes: &[u8], name: &str) -> Result<PlotStyleTable, String> {
    if !bytes.starts_with(b"PIAFILEVERSION_2.0,CTBVER1,compress\r\npmzlibcodec") {
        return Err("Expected a compressed colour-dependent CTB table".into());
    }
    let stream = bytes.get(60..).ok_or("Incomplete CTB header")?;
    let mut data = Vec::new();
    ZlibDecoder::new(stream).take(MAX_TABLE_FILE as u64 + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
    if data.len() > MAX_TABLE_FILE {
        return Err("Expanded CTB table is too large".into());
    }
    parse(&String::from_utf8_lossy(&data), name)
}

fn parse(data: &str, name: &str) -> Result<PlotStyleTable, String> {
    let mut table = PlotStyleTable::color_dependent(name, "CTB: colour, grayscale, screening and lineweight", |_| None);
    let mut weights = std::collections::HashMap::new();
    let mut pens = Vec::new();
    let mut section = "";
    let mut index = None;
    let mut found = false;
    for line in data.lines().map(str::trim) {
        if let Some(key) = line.strip_suffix('{') {
            if section == "plot_style" {
                index = key.parse::<usize>().ok().filter(|i| *i < table.styles.len());
            } else {
                section = key;
            }
        } else if line == "}" {
            if index.take().is_none() {
                section = "";
            }
        } else if let Some((key, value)) = line.split_once('=') {
            if section == "custom_lineweight_table" {
                if let (Ok(i), Ok(mm)) = (key.parse::<usize>(), value.parse::<f64>())
                    && (0.0..=2.11).contains(&mm)
                {
                    weights.insert(i, (mm * 100.0).round() as u16);
                }
                continue;
            }
            let Some(i) = index else { continue };
            let Some(style) = table.styles.get_mut(i) else { continue };
            let Ok(v) = value.parse::<i32>() else { continue };
            match key {
                "color" | "mode_color" => {
                    let [method, r, g, b] = v.to_be_bytes();
                    if method == 0xc2 {
                        style.color = Some(Rgb(r, g, b));
                    }
                    found |= method == 0xc2 || v == -1;
                }
                "color_policy" => style.grayscale = v & 2 != 0,
                "screen" => style.screening = u8::try_from(v.clamp(0, 100)).unwrap_or(100),
                "lineweight" if v > 0 => pens.push((i, v as usize)),
                _ => {}
            }
        }
    }
    if !found {
        return Err("No supported CTB colours found".into());
    }
    for (i, pen) in pens {
        if let Some(style) = table.styles.get_mut(i) {
            style.lineweight = weights.get(&pen).copied();
        }
    }
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_pens_override_only_the_specified_colours() {
        let data = "plot_style{\n0{\ncolor=-1040187392\nlineweight=2\n}\n1{\ncolor=-1\ncolor_policy=3\n}\n}\ncustom_lineweight_table{\n2=0.25\n}";
        use std::io::Write;
        let mut file = b"PIAFILEVERSION_2.0,CTBVER1,compress\r\npmzlibcodec".to_vec();
        file.resize(60, 0);
        let mut encoder = flate2::write::ZlibEncoder::new(file, flate2::Compression::default());
        encoder.write_all(data.as_bytes()).unwrap();
        let t = read(&encoder.finish().unwrap(), "test.ctb").expect("valid pens");
        let red = t.by_color(1).expect("first pen");
        assert_eq!(red.color, Some(Rgb(0, 0, 0)));
        assert_eq!(red.lineweight, Some(25));
        assert!(t.by_color(2).is_some_and(|s| s.grayscale && s.color.is_none()));
        assert!(read(b"truncated", "bad.ctb").is_err());
    }
}
