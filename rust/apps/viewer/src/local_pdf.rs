//! Limited fallback for unencrypted PDFs on systems with Poppler utilities.
//! All changes go to private snapshots. Never send these through the daemon.
use lopdf::{dictionary, Document, Object, ObjectId};
use serde_json::{json, Value};
use std::{fs, path::PathBuf, process::Command};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub struct LocalPdf {
    dir: tempfile::TempDir,
    history: Vec<PathBuf>,
    index: usize,
    saved: Option<usize>,
    sequence: u64,
    pages: Vec<Value>,
    text: Vec<Value>,
    text_start: usize,
}
fn run(c: &mut Command) -> Result<String> {
    let output = c.env("LC_ALL", "C").output()?;
    if !output.status.success() {
        return Err("Poppler could not process this PDF".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
fn inherited<'a>(doc: &'a Document, mut id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    for _ in 0..64 {
        let dict = doc.get_dictionary(id).ok()?;
        if let Ok(value) = dict.get(key) {
            return doc.dereference(value).ok().map(|(_, v)| v);
        }
        id = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}
fn geometry(doc: &Document, id: ObjectId) -> Result<(f32, f32, f32, f32, i64)> {
    let bbox = inherited(doc, id, b"CropBox")
        .or_else(|| inherited(doc, id, b"MediaBox"))
        .ok_or("Missing page bounds")?
        .as_array()?;
    let [a, b, c, d] = bbox.as_slice() else {
        return Err("Invalid page bounds".into());
    };
    let (x, y) = (a.as_float()?, b.as_float()?);
    let rotation = inherited(doc, id, b"Rotate")
        .and_then(|v| v.as_i64().ok())
        .unwrap_or(0)
        .rem_euclid(360);
    Ok((x, y, c.as_float()? - x, d.as_float()? - y, rotation))
}
fn pages(doc: &Document) -> Result<Vec<Value>> {
    doc.page_iter()
        .map(|id| {
            let (_, _, mut w, mut h, r) = geometry(doc, id)?;
            if r % 180 != 0 {
                std::mem::swap(&mut w, &mut h)
            }
            if !(w > 0. && h > 0. && w.max(h) < 100000.) {
                return Err("Unsupported page size".into());
            }
            Ok(json!({"width":w,"height":h}))
        })
        .collect()
}
fn fields(doc: &Document) -> Vec<(ObjectId, String, String)> {
    doc.objects
        .iter()
        .filter_map(|(&id, obj)| {
            let d = obj.as_dict().ok()?;
            if d.get(b"FT").ok()?.as_name().ok()? != b"Tx"
                || d.get(b"Ff").and_then(Object::as_i64).unwrap_or(0) & (1 | 8192) != 0
            {
                return None;
            }
            let name = lopdf::decode_text_string(d.get(b"T").ok()?).ok()?;
            let value = d
                .get(b"V")
                .ok()
                .and_then(|s| lopdf::decode_text_string(s).ok())
                .unwrap_or_default();
            Some((id, name, value))
        })
        .collect()
}
impl LocalPdf {
    pub fn open(path: &str) -> Result<Self> {
        let dir = crate::atomic::private_dir(&std::env::temp_dir())?;
        let base = dir.path().join("0.pdf");
        fs::copy(path, &base)?;
        let doc = Document::load(&base)?;
        if doc.is_encrypted() {
            return Err("Encrypted files require finn-doc-engine".into());
        }
        let pages = pages(&doc)?;
        if pages.is_empty() {
            return Err("Empty document".into());
        }
        run(Command::new("pdftocairo").arg("-v"))?;
        Ok(Self {
            dir,
            history: vec![base],
            index: 0,
            saved: Some(0),
            sequence: 0,
            pages,
            text: vec![],
            text_start: 0,
        })
    }
    pub fn published(&mut self) {
        self.saved = Some(self.index);
    }

    fn status(&self) -> Value {
        json!({"dirty":self.saved!=Some(self.index),"undo":if self.index>0{"Edit"}else{""},"redo":if self.index+1<self.history.len(){"Edit"}else{""}})
    }
    fn read_text(&mut self, page: usize) -> Result<()> {
        // Bound the live word-box cache and return to GTK between batches.
        let start = page / 32 * 32;
        let end = (start + 32).min(self.pages.len());
        let raw = run(Command::new("pdftotext")
            .args([
                "-cropbox",
                "-bbox",
                "-f",
                &(start + 1).to_string(),
                "-l",
                &end.to_string(),
            ])
            .arg(&self.history[self.index])
            .arg("-"))?;
        let mut result = vec![];
        for page in raw.split("<page ").skip(1) {
            let mut boxes = vec![];
            let mut words = vec![];
            for line in page.split("<word ").skip(1) {
                let (attrs, rest) = line.split_once('>').ok_or("Missing word")?;
                let text = quick_xml::escape::unescape(rest.split("</word>").next().unwrap())?
                    .into_owned();
                let attr = |key: &str| -> Result<f64> {
                    Ok(attrs
                        .split_once(key)
                        .ok_or("Missing bounds")?
                        .1
                        .split('"')
                        .next()
                        .unwrap()
                        .parse()?)
                };
                let x = attr("xMin=\"")?;
                let y = attr("yMin=\"")?;
                boxes.push(
                    json!({"x":x,"y":y,"w":attr("xMax=\"")?-x,"h":attr("yMax=\"")?-y,"text":text}),
                );
                words.push(text);
            }
            result.push(json!({"text":words.join(" "),"boxes":boxes}));
        }
        if result.len() != end - start {
            return Err("Missing page data".into());
        }
        self.text_start = start;
        self.text = result;
        Ok(())
    }
    pub fn request(&mut self, q: &Value) -> Result<Value> {
        let mut out = json!({"ok":true,"result":{}});
        let page = q["page"].as_u64().unwrap_or(0) as usize;
        let path = &self.history[self.index];
        match q["cmd"].as_str().unwrap_or_default() {
            "open" => {
                out["pages"] = json!(self.pages);
                out["doc"] = json!({"editable":true,"backend":"Poppler"})
            }
            "render" => {
                let size = self.pages.get(page).ok_or("Unknown page")?;
                let scale = q["scale"].as_f64().ok_or("Missing scale")?.min(
                    6000.
                        / size["width"]
                            .as_f64()
                            .unwrap()
                            .max(size["height"].as_f64().unwrap()),
                );
                let target = self.dir.path().join("render");
                run(Command::new("pdftocairo")
                    .args([
                        "-png",
                        "-cropbox",
                        "-singlefile",
                        "-f",
                        &(page + 1).to_string(),
                        "-r",
                        &(72. * scale).to_string(),
                    ])
                    .arg(path)
                    .arg(&target))?;
                out["path"] = json!(target.with_extension("png"));
            }
            "text" => {
                if !(self.text_start..self.text_start + self.text.len()).contains(&page) {
                    self.read_text(page)?
                }
                out = self
                    .text
                    .get(page - self.text_start)
                    .ok_or("Missing text page")?
                    .clone();
                out["ok"] = json!(true)
            }
            "save" => {
                fs::copy(path, q["path"].as_str().ok_or("Missing output")?)?;
            }
            "undo" | "redo" => {
                let to = if q["cmd"] == "undo" {
                    self.index.checked_sub(1)
                } else {
                    Some(self.index + 1)
                }
                .filter(|i| *i < self.history.len())
                .ok_or("No further history")?;
                self.pages = pages(&Document::load(&self.history[to])?)?;
                self.index = to;
                self.text.clear();
                out["result"] = self.status();
            }
            "tool" => {
                let a = &q["args"];
                let name = q["name"].as_str().unwrap_or_default();
                if name == "doc.info" {
                    out["result"] = json!({"pages":self.pages,"document":self.status()});
                    return Ok(out);
                }

                let mut doc = Document::load(path)?;
                match name {
                    "form.fields" => {
                        out["result"]["fields"] = json!(fields(&doc)
                            .into_iter()
                            .map(
                                |(_, name, value)| json!({"name":name,"value":value,"type":"text"})
                            )
                            .collect::<Vec<_>>());
                        return Ok(out);
                    }
                    "form.fill" => {
                        for (id, name, _) in fields(&doc) {
                            if let Some(value) = a["values"][&name].as_str() {
                                let field = doc.get_object_mut(id)?.as_dict_mut()?;
                                field.set("V", lopdf::text_string(value));
                                field.remove(b"AP");
                            }
                        }
                        let form = match doc.catalog()?.get(b"AcroForm")?.as_reference() {
                            Ok(id) => doc.get_object_mut(id)?,
                            Err(_) => doc.catalog_mut()?.get_mut(b"AcroForm")?,
                        };
                        form.as_dict_mut()?.set("NeedAppearances", true);
                    }
                    "page.rotate" | "annot.add" => {
                        let n = a["page"]
                            .as_u64()
                            .or_else(|| a["pages"][0].as_u64())
                            .ok_or("Missing page")?;
                        let id = *doc.get_pages().get(&(n as u32)).ok_or("Unknown page")?;
                        let (x, y, w, h, r) = geometry(&doc, id)?;
                        if name == "page.rotate" {
                            doc.get_object_mut(id)?.as_dict_mut()?.set(
                                "Rotate",
                                (r + a["degrees"].as_i64().ok_or("Missing angle")?).rem_euclid(360),
                            );
                        } else {
                            let point = |u: f32, v: f32| {
                                let (a, b) = match r {
                                    90 => (v, u),
                                    180 => (w - u, v),
                                    270 => (w - v, h - u),
                                    _ => (u, h - v),
                                };
                                (x + a, y + b)
                            };
                            let note = a["type"] == "note";
                            let coords = if note { &a["at"] } else { &a["quads"][0] };
                            let num = |i: usize| coords[i].as_f64().unwrap_or_default() as f32;
                            let (u, v) = point(num(0), num(1));
                            let (s, t) = if note {
                                (u + 18., v - 18.)
                            } else {
                                point(num(4), num(5))
                            };
                            let mut annot = dictionary! {"Type"=>"Annot","Subtype"=>if note{"Text"}else{"Highlight"},"Rect"=>vec![u.min(s).into(),v.min(t).into(),u.max(s).into(),v.max(t).into()],"F"=>4,"C"=>vec![1.into(),0.85.into(),0.into()]};
                            if let Some(hex) = a["color"]
                                .as_str()
                                .and_then(|c| c.strip_prefix('#'))
                                .and_then(|c| u32::from_str_radix(c, 16).ok())
                            {
                                annot.set(
                                    "C",
                                    [16, 8, 0]
                                        .map(|shift| {
                                            Object::Real(((hex >> shift) & 255u32) as f64 / 255.)
                                        })
                                        .to_vec(),
                                );
                            }
                            if note {
                                annot.set(
                                    "Contents",
                                    lopdf::text_string(a["contents"].as_str().unwrap_or_default()),
                                )
                            } else {
                                let mut quad = vec![];
                                for i in [0, 2, 6, 4] {
                                    let (a, b) = point(num(i), num(i + 1));
                                    quad.push(Object::from(a));
                                    quad.push(Object::from(b));
                                }
                                annot.set("QuadPoints", quad);
                            }
                            let aid = doc.add_object(annot);
                            let mut list = match doc.get_dictionary(id)?.get(b"Annots") {
                                Ok(obj) => doc.dereference(obj)?.1.as_array()?.clone(),
                                Err(_) => vec![],
                            };
                            list.push(aid.into());
                            doc.get_object_mut(id)?.as_dict_mut()?.set("Annots", list);
                        }
                    }
                    _ => return Err("This tool requires finn-doc-engine".into()),
                }
                let next = self.index + 1;
                self.sequence += 1;
                let file = self.dir.path().join(format!("edit-{}.pdf", self.sequence));
                let staged = self.dir.path().join("staging.pdf");
                doc.save(&staged)?;
                let dimensions = pages(&Document::load(&staged)?)?;
                fs::rename(staged, &file)?;
                for discarded in self.history.iter().skip(next) {
                    let _ = fs::remove_file(discarded);
                }
                self.history.truncate(next);
                self.history.push(file);
                self.pages = dimensions;
                if self.saved.is_some_and(|s| s >= next) {
                    self.saved = None
                }
                self.index = next;
                // Limit disk use for long annotation sessions.
                if self.history.len() > 32 {
                    let _ = fs::remove_file(self.history.remove(0));
                    self.index -= 1;
                    self.saved = self.saved.and_then(|i| i.checked_sub(1));
                }
                self.text.clear();
                out["result"] = self.status();
            }
            _ => return Err("Unsupported operation".into()),
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires synthetic Garden.pdf, pdftocairo and pdftotext"]
    fn garden_roundtrip() {
        let path = std::env::var("FINN_TEST_PDF").unwrap();
        let original = fs::read(&path).unwrap();
        let mut pdf = LocalPdf::open(&path).unwrap();
        assert_eq!(pdf.pages.len(), 405);
        let mut hits = 0;
        for page in 0..405 {
            let text = pdf.request(&json!({"cmd":"text","page":page})).unwrap();
            hits += text["text"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .matches("garden")
                .count();
        }
        assert_eq!(hits, 2430);
        let before = pdf.pages[0].clone();
        for (name, args) in [
            (
                "annot.add",
                json!({"type":"highlight","page":1,"quads":[[42,250,352,250,352,270,42,270]]}),
            ),
            (
                "form.fill",
                json!({"values":{"Reviewer":"Sample Reviewer"}}),
            ),
            ("page.rotate", json!({"pages":[1],"degrees":90})),
        ] {
            pdf.request(&json!({"cmd":"tool","name":name,"args":args}))
                .unwrap();
        }
        assert_eq!(pdf.pages[0]["height"], before["width"]);
        pdf.request(&json!({"cmd":"undo"})).unwrap();
        assert_eq!(pdf.pages[0], before);
        pdf.request(&json!({"cmd":"redo"})).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("edited.pdf");
        crate::atomic::publish(Some(std::path::Path::new(&path)), &target, |p| {
            pdf.request(&json!({"cmd":"save","path":p}))
                .map_err(|e| e.to_string())
        })
        .unwrap();
        let mut reopened = LocalPdf::open(target.to_str().unwrap()).unwrap();
        assert_eq!(reopened.pages[0]["height"], before["width"]);
        let form = reopened
            .request(&json!({"cmd":"tool","name":"form.fields"}))
            .unwrap();
        assert_eq!(form["result"]["fields"][0]["value"], "Sample Reviewer");
        let rendered = reopened
            .request(&json!({"cmd":"render","page":0,"scale":1.}))
            .unwrap();
        assert!(fs::read(rendered["path"].as_str().unwrap())
            .unwrap()
            .starts_with(b"\x89PNG"));
        assert_eq!(original, fs::read(path).unwrap());
    }
}
