//! ملفات الطباعة: STL الثنائي و3MF.

use super::mesh::*;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub fn stl(s: &Solid) -> Vec<u8> {
    let mut out = Vec::with_capacity(84 + 50 * s.faces());
    out.extend([0u8; 80]);
    out.extend((s.faces() as u32).to_le_bytes());
    for f in 0..s.faces() {
        for p in [&[unit(s.normal(f))][..], &s.corners(f)].concat() {
            for x in p {
                out.extend((x as f32).to_le_bytes());
            }
        }
        out.extend([0, 0]);
    }
    out
}

/// يقرأ STL، ثنائياً أو نصياً. الرؤوس المتطابقة تصير رأساً واحداً.
pub fn read_stl(bytes: &[u8]) -> Option<(Vec<P3>, Vec<[u32; 3]>)> {
    let count = bytes
        .get(80..84)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let mut corners: Vec<P3> = vec![];
    if count.is_some() && count.and_then(|n| n.checked_mul(50)) == bytes.len().checked_sub(84) {
        for face in bytes[84..].as_chunks::<50>().0 {
            for p in face[12..48].as_chunks::<12>().0 {
                let x = |i: usize| f32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]) as f64;
                corners.push([x(0), x(4), x(8)]);
            }
        }
    } else {
        for line in std::str::from_utf8(bytes).ok()?.lines() {
            if let Some(rest) = line.trim().strip_prefix("vertex") {
                let mut x = rest.split_whitespace().map(|n| n.parse::<f64>());
                corners.push([x.next()?.ok()?, x.next()?.ok()?, x.next()?.ok()?]);
            }
        }
    }
    if corners.is_empty() || corners.iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    let mut seen: HashMap<[i64; 3], u32> = HashMap::new();
    let mut points = vec![];
    let at: Vec<u32> = corners
        .iter()
        .map(|p| {
            let key = p.map(|x| (x * 1e5).round() as i64);
            *seen.entry(key).or_insert_with(|| {
                points.push(*p);
                points.len() as u32 - 1
            })
        })
        .collect();
    let faces = at.as_chunks::<3>().0.to_vec();
    Some((points, faces))
}

/// قطعة في ملف 3MF.
pub struct Part<'a> {
    pub name: &'a str,
    /// ستة أرقام، مثل FF8800.
    pub color: &'a str,
    pub solid: &'a Solid,
}

const TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;
const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#;

fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// عدد بستة منازل بلا أصفار زائدة: جزء من ألف من سمك شعرة.
fn number(out: &mut String, x: f64) {
    let from = out.len();
    let _ = write!(out, "{x:.6}");
    while out.ends_with('0') {
        out.pop();
    }
    if out.ends_with('.') {
        out.pop();
    }
    if &out[from..] == "-0" {
        out.truncate(from);
        out.push('0');
    }
}

/// القطع التي تتداخل مساحاتها على اللوح معاً: دحاريج داخل محمل، أو حلقات سلسلة. برنامج الطابعة
/// يعيد ترتيب الأجسام على اللوح كما يشاء، فلو كُتبت متفرقة لخرجت الدحاريج من محملها.
fn together(parts: &[Part]) -> Vec<Vec<usize>> {
    let flat: Vec<Span3> = parts
        .iter()
        .map(|p| {
            let mut s = p.solid.span();
            (s.low[2], s.high[2]) = (0.0, 0.0);
            s
        })
        .collect();
    let mut sets = Sets::new(parts.len());
    for (i, a) in flat.iter().enumerate() {
        for (j, b) in flat[..i].iter().enumerate() {
            // التلامس عند الحد وحده جوار لا تداخل.
            if (0..2).all(|k| a.low[k] < b.high[k] && b.low[k] < a.high[k]) {
                sets.join(i as u32, j as u32);
            }
        }
    }
    let mut out: Vec<Vec<usize>> = vec![vec![]; parts.len()];
    for i in 0..parts.len() {
        out[sets.root(i as u32) as usize].push(i);
    }
    out.retain(|g| !g.is_empty());
    out
}

pub fn threemf(title: &str, parts: &[Part]) -> zip::result::ZipResult<Vec<u8>> {
    let mut x = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="ar" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">"#,
    );
    let _ = write!(
        x,
        r#"<metadata name="Title">{}</metadata><metadata name="Application">Dad</metadata><resources><basematerials id="1">"#,
        plain(title)
    );
    for p in parts {
        let (name, color) = (plain(p.name), plain(p.color));
        let _ = write!(x, r##"<base name="{name}" displaycolor="#{color}"/>"##);
    }
    x.push_str("</basematerials>");
    for (i, p) in parts.iter().enumerate() {
        let (id, name) = (i + 2, plain(p.name));
        let _ = write!(
            x,
            r#"<object id="{id}" type="model" name="{name}" pid="1" pindex="{i}"><mesh><vertices>"#
        );
        for v in &p.solid.points {
            for (axis, n) in ["<vertex x=\"", "\" y=\"", "\" z=\""].iter().zip(v) {
                x.push_str(axis);
                number(&mut x, *n);
            }
            x.push_str("\"/>");
        }
        x.push_str("</vertices><triangles>");
        for f in p.solid.from.as_chunks::<3>().0 {
            let _ = write!(
                x,
                r#"<triangle v1="{}" v2="{}" v3="{}"/>"#,
                f[0], f[1], f[2]
            );
        }
        x.push_str("</triangles></mesh></object>");
    }
    // مجموعة فيها قطع كثيرة جسم واحد له أجزاء، وغيرها قطعة وحدها.
    let mut items = vec![];
    for group in together(parts) {
        let [first, _, ..] = group.as_slice() else {
            items.extend(group.iter().map(|i| i + 2));
            continue;
        };
        let id = parts.len() + 2 + items.len();
        let name = plain(parts[*first].name);
        let _ = write!(
            x,
            r#"<object id="{id}" type="model" name="{name}"><components>"#
        );
        for i in &group {
            let _ = write!(x, r#"<component objectid="{}"/>"#, i + 2);
        }
        x.push_str("</components></object>");
        items.push(id);
    }
    x.push_str("</resources><build>");
    for id in items {
        let _ = write!(x, r#"<item objectid="{id}"/>"#);
    }
    x.push_str("</build></model>");
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    let how = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, text) in [
        ("[Content_Types].xml", TYPES),
        ("_rels/.rels", RELS),
        ("3D/3dmodel.model", &x),
    ] {
        zip.start_file(name, how)?;
        zip.write_all(text.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}
