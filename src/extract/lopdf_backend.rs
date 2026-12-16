//! Pure-Rust per-page extraction with `lopdf`.

use lopdf::{Document, Object};
use std::path::Path;

use super::{ExtractedContent, ExtractedPage, Extraction, PdfExtractor};
use crate::models::ExtractorKind;

/// Pure-Rust per-page extractor using `lopdf`.
pub struct LopdfExtractor;

impl PdfExtractor for LopdfExtractor {
    fn kind(&self) -> ExtractorKind {
        ExtractorKind::Lopdf
    }

    fn extract_file(&self, path: &Path) -> Result<Extraction, String> {
        let doc = Document::load(path).map_err(|e| e.to_string())?;
        let pages = doc
            .get_pages()
            .iter()
            .map(|(&page_no, &page_id)| ExtractedPage {
                text: doc.extract_text(&[page_no]).unwrap_or_default(),
                images: count_page_images(&doc, page_id),
                layout: None,
            })
            .collect();
        Ok(Extraction {
            encrypted: doc.is_encrypted(),
            content: ExtractedContent::Pages(pages),
        })
    }
}

/// Count image XObjects referenced by a page's resources.
fn count_page_images(doc: &Document, page_id: lopdf::ObjectId) -> usize {
    let mut count = 0;

    let Ok((resource_dict, resource_ids)) = doc.get_page_resources(page_id) else {
        return 0;
    };

    let mut dicts: Vec<&lopdf::Dictionary> = Vec::new();
    if let Some(d) = resource_dict {
        dicts.push(d);
    }
    for id in resource_ids {
        if let Ok(d) = doc.get_dictionary(id) {
            dicts.push(d);
        }
    }

    for res in dicts {
        let xobjects = match res.get(b"XObject") {
            Ok(Object::Dictionary(d)) => Some(d),
            Ok(Object::Reference(id)) => doc.get_dictionary(*id).ok(),
            _ => None,
        };
        if let Some(xobjs) = xobjects {
            for (_, obj) in xobjs.iter() {
                if let Object::Reference(id) = obj {
                    if let Ok(Object::Stream(stream)) = doc.get_object(*id) {
                        if let Ok(Object::Name(subtype)) = stream.dict.get(b"Subtype") {
                            if subtype.as_slice() == b"Image" {
                                count += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    count
}
