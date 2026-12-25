//! What the model says that the settings of a docx (`word/settings.xml`) have to say too:
//! the numbering formats of footnotes and endnotes, the compression of punctuation, the lists
//! of characters that may not begin or end a line, and the compatibility flags the layout
//! reads. A document read from a docx has them in the settings it came from; a document made
//! from an odt, or made new, has them only in the model.
//!
//! An element is put in only when the settings do not say what the model says, at the place
//! the schema gives it (ECMA-376 17.15.1.78 `CT_Settings`, and `CT_Compat` for the flags).

use typeset::{Document, NoteNumFmt};

use crate::read::esc;

const SETTINGS: &[&str] = &[
    "writeProtection",
    "view",
    "zoom",
    "removePersonalInformation",
    "removeDateAndTime",
    "doNotDisplayPageBoundaries",
    "displayBackgroundShape",
    "printPostScriptOverText",
    "printFractionalCharacterWidth",
    "printFormsData",
    "embedTrueTypeFonts",
    "embedSystemFonts",
    "saveSubsetFonts",
    "saveFormsData",
    "mirrorMargins",
    "alignBordersAndEdges",
    "bordersDoNotSurroundHeader",
    "bordersDoNotSurroundFooter",
    "gutterAtTop",
    "hideSpellingErrors",
    "hideGrammaticalErrors",
    "activeWritingStyle",
    "proofState",
    "formsDesign",
    "attachedTemplate",
    "linkStyles",
    "stylePaneFormatFilter",
    "stylePaneSortMethod",
    "documentType",
    "mailMerge",
    "revisionView",
    "trackRevisions",
    "doNotTrackMoves",
    "doNotTrackFormatting",
    "documentProtection",
    "autoFormatOverride",
    "styleLockTheme",
    "styleLockQFSet",
    "defaultTabStop",
    "autoHyphenation",
    "consecutiveHyphenLimit",
    "hyphenationZone",
    "doNotHyphenateCaps",
    "showEnvelope",
    "summaryLength",
    "clickAndTypeStyle",
    "defaultTableStyle",
    "evenAndOddHeaders",
    "bookFoldRevPrinting",
    "bookFoldPrinting",
    "bookFoldPrintingSheets",
    "drawingGridHorizontalSpacing",
    "drawingGridVerticalSpacing",
    "displayHorizontalDrawingGridEvery",
    "displayVerticalDrawingGridEvery",
    "doNotUseMarginsForDrawingGridOrigin",
    "drawingGridHorizontalOrigin",
    "drawingGridVerticalOrigin",
    "doNotShadeFormData",
    "noPunctuationKerning",
    "characterSpacingControl",
    "printTwoOnOne",
    "strictFirstAndLastChars",
    "noLineBreaksAfter",
    "noLineBreaksBefore",
    "savePreviewPicture",
    "doNotValidateAgainstSchema",
    "saveInvalidXml",
    "ignoreMixedContent",
    "alwaysShowPlaceholderText",
    "doNotDemarcateInvalidXml",
    "saveXmlDataOnly",
    "useXSLTWhenSaving",
    "saveThroughXslt",
    "showXMLTags",
    "alwaysMergeEmptyNamespace",
    "updateFields",
    "hdrShapeDefaults",
    "footnotePr",
    "endnotePr",
    "compat",
    "docVars",
    "rsids",
    "attachedSchema",
    "themeFontLang",
    "clrSchemeMapping",
    "doNotIncludeSubdocsInStats",
    "doNotAutoCompressPictures",
    "forceUpgrade",
    "captions",
    "readModeInkLockDown",
    "smartTagType",
    "shapeDefaults",
    "doNotEmbedSmartTags",
    "decimalSymbol",
    "listSeparator",
];
const COMPAT: &[&str] = &[
    "useSingleBorderforContiguousCells",
    "wpJustification",
    "noTabHangInd",
    "noLeading",
    "spaceForUL",
    "noColumnBalance",
    "balanceSingleByteDoubleByteWidth",
    "noExtraLineSpacing",
    "doNotLeaveBackslashAlone",
    "ulTrailSpace",
    "doNotExpandShiftReturn",
    "spacingInWholePoints",
    "lineWrapLikeWord6",
    "printBodyTextBeforeHeader",
    "printColBlack",
    "wpSpaceWidth",
    "showBreaksInFrames",
    "subFontBySize",
    "suppressBottomSpacing",
    "suppressTopSpacing",
    "suppressSpacingAtTopOfPage",
    "suppressTopSpacingWP",
    "suppressSpBfAfterPgBrk",
    "swapBordersFacingPages",
    "convMailMergeEsc",
    "truncateFontHeightsLikeWP6",
    "mwSmallCaps",
    "usePrinterMetrics",
    "doNotSuppressParagraphBorders",
    "wrapTrailSpaces",
    "footnoteLayoutLikeWW8",
    "shapeLayoutLikeWW8",
    "alignTablesRowByRow",
    "forgetLastTabAlignment",
    "adjustLineHeightInTable",
    "autoSpaceLikeWord95",
    "noSpaceRaiseLower",
    "doNotUseHTMLParagraphAutoSpacing",
    "layoutRawTableWidth",
    "layoutTableRowsApart",
    "useWord97LineBreakRules",
    "doNotBreakWrappedTables",
    "doNotSnapToGridInCell",
    "selectFldWithFirstOrLastChar",
    "applyBreakingRules",
    "doNotWrapTextWithPunct",
    "doNotUseEastAsianBreakRules",
    "useWord2002TableStyleRules",
    "growAutofit",
    "useFELayout",
    "useNormalStyleForList",
    "doNotUseIndentAsNumberingTabStop",
    "useAltKinsokuLineBreakRules",
    "allowSpaceOfSameStyleInTable",
    "doNotSuppressIndentation",
    "doNotAutofitConstrainedTables",
    "autofitToFirstFixedWidthCell",
    "underlineTabInNumList",
    "displayHangulFixedWidth",
    "splitPgBreakAndParaMark",
    "doNotVertAlignCellWithSp",
    "doNotBreakConstrainedForcedTable",
    "doNotVertAlignInTxbx",
    "useAnsiKerningPairs",
    "cachedColBalance",
    "compatSetting",
];

/// The value of `w:numFmt` for a note numbering format
fn num_fmt_name(f: NoteNumFmt) -> &'static str {
    match f {
        NoteNumFmt::Decimal => "decimal",
        NoteNumFmt::LowerRoman => "lowerRoman",
        NoteNumFmt::UpperRoman => "upperRoman",
        NoteNumFmt::LowerLetter => "lowerLetter",
        NoteNumFmt::UpperLetter => "upperLetter",
    }
}

/// The first place in `st[from..to]` where one of the elements that follow `name` in `order`
/// starts; the end of the range when none does
fn place(st: &str, from: usize, to: usize, order: &[&str], name: &str) -> usize {
    let Some(at) = order.iter().position(|n| *n == name) else { return to };
    let mut best = to;
    for later in &order[at + 1..] {
        let open = format!("<w:{later}");
        let mut i = from;
        while let Some(j) = st[i..to].find(&open).map(|j| j + i) {
            let rest = &st[j + open.len()..];
            if rest.starts_with([' ', '/', '>']) {
                best = best.min(j);
                break;
            }
            i = j + open.len();
        }
    }
    best
}

pub(super) fn put_setting(st: &mut String, name: &str, xml: &str) {
    let end = st.rfind("</w:settings>").unwrap_or(st.len());
    let at = place(st, 0, end, SETTINGS, name);
    st.insert_str(at, xml);
}

/// Put a compatibility flag inside `w:compat`, which is made when the settings have none
fn put_compat(st: &mut String, name: &str) {
    let xml = format!("<w:{name}/>");
    if let Some(i) = st.find("<w:compat/>") {
        st.replace_range(i..i + 11, &format!("<w:compat>{xml}</w:compat>"));
        return;
    }
    let open = st.find("<w:compat>").map(|i| i + "<w:compat>".len());
    let Some(from) = open else {
        put_setting(st, "compat", &format!("<w:compat>{xml}</w:compat>"));
        return;
    };
    let to = st[from..].find("</w:compat>").map_or(st.len(), |j| j + from);
    let at = place(st, from, to, COMPAT, name);
    st.insert_str(at, &xml);
}

/// The numbering format inside `w:footnotePr` or `w:endnotePr` of the settings, as the reader
/// takes it. `None` when the settings say nothing
fn note_fmt_in(st: &str, tag: &str) -> Option<NoteNumFmt> {
    let open = format!("<w:{tag}>");
    let s0 = st.find(&open)? + open.len();
    let e0 = s0 + st[s0..].find(&format!("</w:{tag}>"))?;
    let seg = &st[s0..e0];
    let k = "<w:numFmt w:val=\"";
    let v0 = seg.find(k)? + k.len();
    let v1 = seg[v0..].find('"')? + v0;
    Some(NoteNumFmt::from_docx(&seg[v0..v1]))
}

fn put_note_fmt(st: &mut String, tag: &str, f: NoteNumFmt) {
    let el = format!(r#"<w:numFmt w:val="{}"/>"#, num_fmt_name(f));
    let open = format!("<w:{tag}>");
    if let Some(i) = st.find(&open) {
        let s0 = i + open.len();
        let e0 = s0 + st[s0..].find(&format!("</w:{tag}>")).unwrap_or(0);
        // The schema has `w:pos` first and `w:numFmt` after it
        let seg = &st[s0..e0];
        if let Some(j) = seg.find("<w:numFmt") {
            let k = seg[j..].find("/>").map_or(seg.len(), |k| j + k + 2);
            st.replace_range(s0 + j..s0 + k, &el);
        } else {
            let after_pos = seg.find("<w:pos").and_then(|j| seg[j..].find("/>").map(|k| j + k + 2)).unwrap_or(0);
            st.insert_str(s0 + after_pos, &el);
        }
        return;
    }
    put_setting(st, tag, &format!("<w:{tag}>{el}</w:{tag}>"));
}

/// The settings with what the model says put in. Nothing changes when they say it already
pub(super) fn with_model(settings: &str, doc: &Document) -> String {
    let mut st = settings.to_string();
    // Recording of changes (17.15.1.90)
    let says_track = st.find("<w:trackRevisions").is_some_and(|i| {
        let head = &st[i..(i + 60).min(st.len())];
        let e = head.find('>').unwrap_or(head.len());
        !(head[..e].contains("w:val=\"0\"") || head[..e].contains("w:val=\"false\"") || head[..e].contains("w:val=\"off\""))
    });
    if doc.docx_settings.track_revisions && !says_track {
        if let Some(i) = st.find("<w:trackRevisions") {
            let j = st[i..].find("/>").map_or(st.len(), |j| i + j + 2);
            st.replace_range(i..j, "<w:trackRevisions/>");
        } else {
            put_setting(&mut st, "trackRevisions", "<w:trackRevisions/>");
        }
    } else if !doc.docx_settings.track_revisions && says_track {
        if let Some(i) = st.find("<w:trackRevisions") {
            let j = st[i..].find("/>").map_or(st.len(), |j| i + j + 2);
            st.replace_range(i..j, "");
        }
    }
    // Document protection (17.15.1.29), with the attributes of its password, at the place the
    // schema gives it
    if let Some(i) = st.find("<w:documentProtection") {
        if let Some(j) = st[i..].find("/>") {
            st.replace_range(i..i + j + 2, "");
        }
    }
    if let Some(edit) = &doc.protection {
        let mut el = format!(r#"<w:documentProtection w:edit="{}" w:enforcement="1""#, esc(edit));
        for (n, v) in &doc.docx_settings.protection_pw {
            el.push_str(&format!(r#" {}="{}""#, n, esc(v)));
        }
        el.push_str("/>");
        put_setting(&mut st, "documentProtection", &el);
    }
    // Punctuation compression (17.15.1.18). The reader takes `compressPunctuation…` as on and
    // anything else, or nothing, as off
    let says_compress = st.find("<w:characterSpacingControl").is_some_and(|i| {
        let head = &st[i..(i + 80).min(st.len())];
        head.contains("compressPunctuation")
    });
    if doc.compress_punct && !says_compress {
        if let Some(i) = st.find("<w:characterSpacingControl") {
            let j = st[i..].find("/>").map_or(st.len(), |j| i + j + 2);
            st.replace_range(i..j, r#"<w:characterSpacingControl w:val="compressPunctuation"/>"#);
        } else {
            put_setting(&mut st, "characterSpacingControl", r#"<w:characterSpacingControl w:val="compressPunctuation"/>"#);
        }
    }
    // The lists of characters that may not end or begin a line, and the strict rule (17.15.1.58,
    // 17.15.1.59, 17.15.1.82), in the schema's order
    let k = &doc.kinsoku_rules;
    if k.strict && !st.contains("<w:strictFirstAndLastChars") {
        put_setting(&mut st, "strictFirstAndLastChars", "<w:strictFirstAndLastChars/>");
    }
    if !k.strict {
        // Switched back to the standard level: remove the element only when it is on
        // (`w:val="0"` already means standard and stays as it is)
        if let Some(i) = st.find("<w:strictFirstAndLastChars") {
            let j = st[i..].find("/>").map_or(st.len(), |j| i + j + 2);
            let tag = &st[i..j];
            if !(tag.contains("w:val=\"0\"") || tag.contains("w:val=\"false\"") || tag.contains("w:val=\"off\"")) {
                st.replace_range(i..j, "");
            }
        }
    }
    if let Some(l) = k.no_end.as_deref().filter(|_| !st.contains("<w:noLineBreaksAfter")) {
        put_setting(&mut st, "noLineBreaksAfter", &format!(r#"<w:noLineBreaksAfter w:lang="ja-JP" w:val="{}"/>"#, esc(l)));
    }
    if let Some(l) = k.no_start.as_deref().filter(|_| !st.contains("<w:noLineBreaksBefore")) {
        put_setting(&mut st, "noLineBreaksBefore", &format!(r#"<w:noLineBreaksBefore w:lang="ja-JP" w:val="{}"/>"#, esc(l)));
    }
    // Footnote and endnote numbering (17.11.12, 17.11.17, 17.11.18). Silent settings mean
    // decimal for footnotes and lower roman for endnotes
    // (only a document that has such notes: a new document says nothing about the ones it has not)
    if doc.footnotes.iter().any(|f| !f.endnote)
        && note_fmt_in(&st, "footnotePr").unwrap_or(NoteNumFmt::Decimal) != doc.footnote_fmt
    {
        put_note_fmt(&mut st, "footnotePr", doc.footnote_fmt);
    }
    if doc.footnotes.iter().any(|f| f.endnote)
        && note_fmt_in(&st, "endnotePr").unwrap_or(NoteNumFmt::LowerRoman) != doc.endnote_fmt
    {
        put_note_fmt(&mut st, "endnotePr", doc.endnote_fmt);
    }
    // The distance of the default tab stops (17.15.1.25), which an odt states too
    if let Some(t) = doc.kinsoku_rules.tab_twips.filter(|t| *t > 0 && !st.contains("<w:defaultTabStop")) {
        put_setting(&mut st, "defaultTabStop", &format!(r#"<w:defaultTabStop w:val="{t}"/>"#));
    }
    // Compatibility flags (ECMA-376 Part 1 17.15.3.3, Part 4 14.8.3.15 and 14.8.3.58)
    let even = doc.odf_compat.as_ref().is_some_and(|c| c.iter().any(|(n, _, v)| n == typeset::font::ODF_EVEN_SPACES && v == "true"));
    if (doc.balance_sbcs || even) && !st.contains("<w:balanceSingleByteDoubleByteWidth") {
        put_compat(&mut st, "balanceSingleByteDoubleByteWidth");
    }
    if !doc.kinsoku_rules.spread_at_break && !st.contains("<w:doNotExpandShiftReturn") {
        put_compat(&mut st, "doNotExpandShiftReturn");
    }
    if doc.wrap_trail_spaces && !st.contains("<w:wrapTrailSpaces") {
        put_compat(&mut st, "wrapTrailSpaces");
    }
    if doc.no_html_auto_space && !st.contains("<w:doNotUseHTMLParagraphAutoSpacing") {
        put_compat(&mut st, "doNotUseHTMLParagraphAutoSpacing");
    }
    st
}

/// Whether the settings of a package that has none need a part for what the model says
pub(super) fn needed(doc: &Document) -> bool {
    let empty = r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"></w:settings>"#;
    with_model(empty, doc) != empty
}
