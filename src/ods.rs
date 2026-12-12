//! Минимален генератор на ODS (OpenDocument Spreadsheet) без външни зависимости.
//! Поддържа текст и числа; структурата е валиден ODS 1.2.

#[derive(Debug, Clone)]
pub enum OdsCell {
    Text(String),
    Number(f64),
    Empty,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn u16_le(v: u16, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn u32_le(v: u32, out: &mut Vec<u8>) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Пише ZIP със stored (некомпресирани) записи.
fn zip_stored(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let name_bytes = name.as_bytes();
        // Local file header
        u32_le(0x0403_4b50, &mut out);
        u16_le(20, &mut out); // version needed
        u16_le(0, &mut out); // flags
        u16_le(0, &mut out); // method: stored
        u16_le(0, &mut out); // time
        u16_le(0x21, &mut out); // date: 1980-01-01
        u32_le(crc, &mut out);
        u32_le(data.len() as u32, &mut out);
        u32_le(data.len() as u32, &mut out);
        u16_le(name_bytes.len() as u16, &mut out);
        u16_le(0, &mut out); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        // Central directory record
        u32_le(0x0201_4b50, &mut central);
        u16_le(20, &mut central);
        u16_le(20, &mut central);
        u16_le(0, &mut central);
        u16_le(0, &mut central);
        u16_le(0, &mut central);
        u16_le(0x21, &mut central);
        u32_le(crc, &mut central);
        u32_le(data.len() as u32, &mut central);
        u32_le(data.len() as u32, &mut central);
        u16_le(name_bytes.len() as u16, &mut central);
        u16_le(0, &mut central);
        u16_le(0, &mut central);
        u16_le(0, &mut central);
        u16_le(0, &mut central);
        u32_le(0, &mut central);
        u32_le(offset, &mut central);
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    // EOCD
    u32_le(0x0605_4b50, &mut out);
    u16_le(0, &mut out);
    u16_le(0, &mut out);
    u16_le(entries.len() as u16, &mut out);
    u16_le(entries.len() as u16, &mut out);
    u32_le(cd_size, &mut out);
    u32_le(cd_offset, &mut out);
    u16_le(0, &mut out);
    out
}

fn content_xml(sheet: &str, rows: &[Vec<OdsCell>]) -> String {
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str("<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" office:version=\"1.2\">");
    x.push_str("<office:body><office:spreadsheet>");
    x.push_str(&format!("<table:table table:name=\"{}\">", xml_escape(sheet)));
    for row in rows {
        x.push_str("<table:table-row>");
        for cell in row {
            match cell {
                OdsCell::Empty => x.push_str("<table:table-cell/>"),
                OdsCell::Text(t) => {
                    x.push_str("<table:table-cell office:value-type=\"string\"><text:p>");
                    x.push_str(&xml_escape(t));
                    x.push_str("</text:p></table:table-cell>");
                }
                OdsCell::Number(n) => {
                    x.push_str("<table:table-cell office:value-type=\"float\" office:value=\"");
                    x.push_str(&format!("{:.2}", n));
                    x.push_str("\"><text:p>");
                    x.push_str(&format!("{:.2}", n));
                    x.push_str("</text:p></table:table-cell>");
                }
            }
        }
        x.push_str("</table:table-row>");
    }
    x.push_str("</table:table></office:spreadsheet></office:body></office:document-content>");
    x
}

fn manifest_xml() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\">\
<manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.spreadsheet\"/>\
<manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
</manifest:manifest>"
        .to_string()
}

/// Сваля байтове като файл в браузъра (само web изграждане).
pub fn download_bytes(name: &str, data: &[u8]) {
    #[cfg(not(feature = "web"))]
    {
        let _ = (name, data);
    }
    #[cfg(feature = "web")]
    {
    use wasm_bindgen::JsCast;
    let arr = js_sys::Uint8Array::from(data);
    let parts = js_sys::Array::new();
    parts.push(&arr);
    let blob = match web_sys::Blob::new_with_u8_array_sequence(&parts) {
        Ok(b) => b,
        Err(_) => return,
    };
    let url = match web_sys::Url::create_object_url_with_blob(&blob) {
        Ok(u) => u,
        Err(_) => return,
    };
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        if let Ok(a) = doc
            .create_element("a")
            .unwrap()
            .dyn_into::<web_sys::HtmlAnchorElement>()
        {
            a.set_href(&url);
            a.set_download(name);
            a.click();
        }
    }
    let _ = web_sys::Url::revoke_object_url(&url);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ods_zip_is_well_formed() {
        let rows = vec![
            vec![OdsCell::Text("Продукт".into()), OdsCell::Number(6.5)],
            vec![OdsCell::Text("Кафе".into()), OdsCell::Number(39.0)],
        ];
        let bytes = build_ods("Справка", &rows);
        assert_eq!(&bytes[0..4], b"PK\x03\x04", "ZIP local header");
        let all = String::from_utf8_lossy(&bytes);
        assert!(all.contains("mimetype"));
        assert!(all.contains("application/vnd.oasis.opendocument.spreadsheet"));
        assert!(all.contains("Кафе"));
    }
}

/// Сглобява ODS файл от редове.
pub fn build_ods(sheet: &str, rows: &[Vec<OdsCell>]) -> Vec<u8> {
    let entries: Vec<(&str, Vec<u8>)> = vec![
        ("mimetype", b"application/vnd.oasis.opendocument.spreadsheet".to_vec()),
        ("META-INF/manifest.xml", manifest_xml().into_bytes()),
        ("content.xml", content_xml(sheet, rows).into_bytes()),
    ];
    zip_stored(&entries)
}

/// Decode standard-alphabet base64. Pure Rust — works on web and server.
pub fn base64_decode(input: &str) -> Vec<u8> {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut table = [255u8; 256];
    for (i, &c) in B64.iter().enumerate() {
        table[c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut nbits = 0u32;
    for &b in input.as_bytes() {
        if b == b'=' || b == b'\n' || b == b'\r' || b == b' ' {
            continue;
        }
        let v = table[b as usize];
        if v == 255 {
            continue;
        }
        acc = (acc << 6) | v as u32;
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push((acc >> nbits) as u8);
        }
    }
    out
}
