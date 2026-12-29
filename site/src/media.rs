use serde_json::Value;
use std::{fs, path::Path, process::Command};

const KIB: u64 = 1024;
const MIB: u64 = KIB * KIB;

fn budget(path: &Path, bytes: u64, target: u64, limit: u64) {
    assert!(
        bytes <= limit,
        "{}: {bytes} bytes exceed {limit}, trim or compress the source before export",
        path.display()
    );
    if bytes > target {
        eprintln!(
            "warning: {}: {bytes} bytes exceed target {target}, consider a smaller export",
            path.display()
        );
    }
}

pub fn total(path: &Path, bytes: u64) {
    budget(path, bytes, 2 * MIB, 8 * MIB);
}

// Keep diagrams static even when someone opens the SVG as a document.
fn svg(path: &Path, data: &[u8]) {
    const SVG: &str = "http://www.w3.org/2000/svg";
    let name = path.display();
    let xml = std::str::from_utf8(data).unwrap_or_else(|e| panic!("{name}: export UTF-8 SVG: {e}"));
    let doc =
        roxmltree::Document::parse(xml).unwrap_or_else(|e| panic!("{name}: invalid SVG: {e}"));
    assert!(
        doc.root_element().has_tag_name((SVG, "svg")),
        "{name}: expected SVG root"
    );
    for node in doc.descendants() {
        assert!(!node.is_pi(), "{name}: remove XML processing instructions");
        if !node.is_element() {
            continue;
        }
        let tag = node.tag_name();
        assert!(
            tag.namespace() == Some(SVG)
                && matches!(
                    tag.name(),
                    "svg"
                        | "g"
                        | "defs"
                        | "title"
                        | "desc"
                        | "path"
                        | "rect"
                        | "circle"
                        | "ellipse"
                        | "line"
                        | "polyline"
                        | "polygon"
                        | "text"
                        | "tspan"
                        | "use"
                        | "symbol"
                        | "linearGradient"
                        | "radialGradient"
                        | "stop"
                        | "clipPath"
                        | "mask"
                        | "marker"
                        | "pattern"
                ),
            "{name}: remove <{}>, use static SVG shapes",
            tag.name()
        );
        for attr in node.attributes() {
            let key = attr.name().to_ascii_lowercase();
            let value = attr.value().trim().to_ascii_lowercase();
            let local = |s: &str| {
                s.starts_with('#')
                    && s.len() > 1
                    && s[1..]
                        .chars()
                        .all(|c| c.is_alphanumeric() || "_.-".contains(c))
            };
            let paint = value
                .strip_prefix("url(")
                .and_then(|s| s.strip_suffix(')'))
                .is_some_and(local);
            assert!(
                !key.starts_with("on")
                    && !matches!(key.as_str(), "style" | "base" | "src")
                    && (key != "href" || local(&value))
                    && !value.contains('\\')
                    && !value.contains("/*")
                    && (!value.contains("url(") || paint),
                "{name}: remove {}={:?}, use presentation attributes and local fragments only",
                attr.name(),
                attr.value()
            );
        }
    }
}

fn probe(path: &Path, format: &str) -> Value {
    const FIELDS: &str = "format=duration:format_tags=major_brand:\
        stream=codec_name,codec_type,width,height,color_transfer,color_primaries,nb_read_frames";
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-protocol_whitelist", "file", "-f", format])
        .args([
            "-count_frames",
            "-show_entries",
            FIELDS,
            "-of",
            "json",
            "-i",
        ])
        .arg(path)
        .output()
        .unwrap_or_else(|e| panic!("{}: install ffprobe: {e}", path.display()));
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}: cannot decode {format}, re-export the file: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("{}: invalid ffprobe output: {e}", path.display()))
}

fn dimensions(path: &Path, w: u64, h: u64) -> (u64, u64) {
    assert!(
        w.min(h) > 0 && w.min(h) <= 1080 && w.max(h) <= 1920,
        "{}: {w}×{h}, fit within 1920×1080 or 1080×1920 without stretching",
        path.display()
    );
    (w, h)
}

pub fn check(path: &Path, poster: bool) -> Option<(u64, u64)> {
    let name = path.display();
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let bytes = path
        .metadata()
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .len();
    assert!(
        !poster || ext == "avif",
        "{name}: export the poster as AVIF"
    );
    let format = match ext {
        "avif" => {
            if poster {
                budget(path, bytes, 100 * KIB, 200 * KIB);
            } else {
                budget(path, bytes, 500 * KIB, MIB);
            }
            "mov"
        }
        "webm" => {
            budget(path, bytes, 3 * MIB, 5 * MIB);
            // FFmpeg shares a demuxer for Matroska and WebM. Check the EBML DocType too.
            let data = fs::read(path).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(
                data.starts_with(b"\x1a\x45\xdf\xa3")
                    && data[..data.len().min(4096)]
                        .windows(7)
                        .any(|w| w == b"\x42\x82\x84webm"),
                "{name}: export WebM with a webm DocType"
            );
            "matroska"
        }
        "opus" => "ogg",
        "svg" => {
            svg(
                path,
                &fs::read(path).unwrap_or_else(|e| panic!("{name}: {e}")),
            );
            return None;
        }
        _ => panic!("{name}: use .avif, .webm, .opus or .svg"),
    };
    let info = probe(path, format);
    let streams = info["streams"]
        .as_array()
        .unwrap_or_else(|| panic!("{name}: missing media streams"));
    let mut video = None;
    let mut audio = false;
    for stream in streams {
        assert!(
            stream["nb_read_frames"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .is_some_and(|n| n > 0),
            "{name}: empty stream, re-export the file"
        );
        match stream["codec_type"].as_str() {
            Some("video") if video.is_none() && ext != "opus" => video = Some(stream),
            Some("audio") if !audio && ext != "avif" && stream["codec_name"] == "opus" => {
                audio = true
            }
            _ => panic!(
                "{name}: unsupported {stream}, keep one video stream and optional Opus audio or standalone Opus"
            ),
        }
    }
    if ext == "opus" {
        assert!(audio, "{name}: expected Ogg Opus audio");
        return None;
    }
    let v = video.unwrap_or_else(|| panic!("{name}: missing video stream"));
    if ext == "avif" {
        assert!(
            info["format"]["tags"]["major_brand"] == "avif"
                && v["codec_name"] == "av1"
                && v["nb_read_frames"] == "1"
                && v["color_primaries"] == "bt709"
                && v["color_transfer"] == "iec61966-2-1",
            "{name}: export one sRGB AVIF frame with BT.709 primaries, got {v}"
        );
    } else {
        assert!(
            matches!(v["codec_name"].as_str(), Some("av1" | "vp9")),
            "{name}: export VP9 or AV1 video, got {}",
            v["codec_name"]
        );
        let duration = info["format"]["duration"]
            .as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or_else(|| panic!("{name}: export WebM with a duration"));
        if duration > 15.0 {
            eprintln!("warning: {name}: {duration} seconds, consider trimming to 15 seconds");
        }
    }
    Some(dimensions(
        path,
        v["width"].as_u64().unwrap_or_default(),
        v["height"].as_u64().unwrap_or_default(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::catch_unwind;

    #[test]
    fn sizes_and_orientation() {
        let path = Path::new("sample");
        total(path, 8 * MIB);
        assert!(catch_unwind(|| total(path, 8 * MIB + 1)).is_err());
        assert_eq!(dimensions(path, 1080, 1920), (1080, 1920));
        for (w, h) in [(1921, 900), (1081, 1081), (0, 720)] {
            assert!(catch_unwind(|| dimensions(path, w, h)).is_err());
        }
    }

    #[test]
    fn poster_and_image_budgets_are_distinct() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("still.avif");
        assert!(
            Command::new("ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i", "color=size=32x64"])
                .args(["-vf", "setparams=color_primaries=bt709:color_trc=iec61966-2-1:colorspace=bt709:range=full"])
                .args([
                    "-frames:v",
                    "1",
                    "-c:v",
                    "libaom-av1",
                    "-still-picture",
                    "1"
                ])
                .args(["-color_trc", "iec61966-2-1", "-color_primaries", "bt709"])
                .args(["-colorspace", "bt709", "-color_range", "pc"])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(check(&path, true), Some((32, 64)));
        let mut data = fs::read(&path).unwrap();
        // Append a valid ISO BMFF free-space box, leaving the image untouched.
        data.extend((200_u32 * 1024).to_be_bytes());
        data.extend(b"free");
        data.resize(data.len() + 200 * 1024 - 8, 0);
        fs::write(&path, data).unwrap();
        assert_eq!(check(&path, false), Some((32, 64)));
        assert!(catch_unwind(|| check(&path, true)).is_err());
    }

    #[test]
    fn static_vectors_only() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("diagram.svg");
        let write = |body: &str| {
            fs::write(
                &path,
                format!("<svg xmlns='http://www.w3.org/2000/svg'>{body}</svg>"),
            )
            .unwrap()
        };
        write("<path fill='url(#shade)'/>");
        assert_eq!(check(&path, false), None);
        assert!(catch_unwind(|| check(&path, true)).is_err());
        for body in [
            "<script/>",
            "<rect onclick='x'/>",
            "<image href='data:image/png,x'/>",
            "<use href='https://example.com'/>",
            "<path fill='URL(https://example.com)'/>",
            "<style/>",
            "<g xml:base='https://example.com'/>",
        ] {
            write(body);
            assert!(catch_unwind(|| check(&path, false)).is_err(), "{body}");
        }
    }

    #[test]
    fn inspect_real_streams() {
        let tmp = tempfile::tempdir().unwrap();
        let video = tmp.path().join("test.webm");
        let audio = tmp.path().join("test.opus");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=size=64x32:duration=0.2",
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=d=0.2",
                    "-c:v",
                    "libvpx-vp9",
                    "-c:a",
                    "libopus"
                ])
                .arg(&video)
                .args(["-c:a", "libopus"])
                .arg(&audio)
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(check(&video, false), Some((64, 32)));
        assert_eq!(check(&audio, false), None);
        let fake = tmp.path().join("fake.avif");
        fs::copy(audio, &fake).unwrap();
        assert!(catch_unwind(|| check(&fake, false)).is_err());
    }
}
