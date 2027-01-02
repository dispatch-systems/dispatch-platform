//! The same letter form as frontend/notice/Notice.tsx. Coordinates are points from the
//! top left, with text positioned by its baseline. Extra ruled lines push the rest of
//! the form down and onto another page, keeping the employee's response at the end.
use crate::{ConductFinalKind, ConductTier, ConductWriteup};
use dispatch_core::{Error, Result, foundation::clock};
use krilla::{
    Document,
    geom::{PathBuilder, Point, Rect},
    page::PageSettings,
    paint::{LineCap, LineJoin, Stroke},
    surface::Surface,
    text::{Font, GlyphId, KrillaGlyph},
};
use parley::{
    FontContext, FontStyle, FontWeight, Layout, LayoutContext, OverflowWrap, StyleProperty,
    fontique::Blob,
};
use std::{collections::HashMap, rc::Rc, sync::Arc};

pub(crate) struct Response<'a> {
    pub day: &'a str,
    pub at: &'a str,
    pub channel: &'a str,
    pub comments: &'a str,
    pub typed: &'a str,
    pub strokes: &'a [Vec<[u16; 2]>],
    pub refused: bool,
}

const TITLE: &str = "Corrective Action Notice";
const LEFT: f32 = 72.5;
const RIGHT: f32 = 539.8;
const SPACING: f32 = 18.8;
const BOTTOM: f32 = 753.0;

/// The original paper to print, or the copy with the employee's response.
pub(crate) fn render(w: &ConductWriteup, response: Option<&Response<'_>>) -> Result<Vec<u8>> {
    let mut form = Form::new();
    let day = printed(&w.row.written_on)?;
    form.header(w, &day);
    form.section("1.", "Statement of the problem (violation of rules, standards, practices, or unsatisfactory performance):", &w.statement);
    form.section(
        "2.",
        "Prior discussion or warnings on this subject (oral, written, dates):",
        &w.prior,
    );
    form.section("3.", "Summary of corrective action discussed (include dates for improvement and plans for follow-up):", &w.plan);
    form.supervisor(&w.row.supervisor_name, &day);
    form.employee(response)?;
    form.finish()
}

fn failed() -> Error {
    Error::new("conduct_pdf_failed", 500)
}

fn printed(day: &str) -> Result<String> {
    let date = clock::date(day)?;
    Ok(date.strftime("%m/%d/%Y").to_string())
}

#[derive(Clone, Copy)]
enum Face {
    Label,
    Bold,
    Italic,
    Fine,
    Answer,
    Signature,
    Small,
}
use Face::*;

struct Form {
    fonts: FontContext,
    layout: LayoutContext<()>,
    pages: Vec<Sheet>,
    sheet: Sheet,
    y: f32,
}

impl Form {
    fn new() -> Self {
        // Parley is built without system fonts. Use the notice's own faces first,
        // with embedded fallbacks for names outside their character sets.
        let mut fonts = FontContext::new();
        let faces: &[&[u8]] = &[
            include_bytes!("../api/fonts/LiberationSansNarrow-Regular.ttf"),
            include_bytes!("../api/fonts/LiberationSansNarrow-Bold.ttf"),
            include_bytes!("../api/fonts/LiberationSansNarrow-Italic.ttf"),
            include_bytes!("../api/fonts/LiberationSans-Regular.ttf"),
            include_bytes!("../api/fonts/PinyonScript-Regular.ttf"),
            include_bytes!("fonts/NotoSansArabic-Regular.ttf"),
            include_bytes!("fonts/NotoSansHebrew-Regular.ttf"),
            include_bytes!("fonts/NotoSansCJKsc-Fallback.otf"),
            include_bytes!("fonts/NotoEmoji-Regular.ttf"),
        ];
        for &bytes in faces {
            fonts
                .collection
                .register_fonts(Blob::new(Arc::new(bytes)), None);
        }
        Self {
            fonts,
            layout: LayoutContext::new(),
            pages: Vec::new(),
            sheet: Sheet::default(),
            y: 0.0,
        }
    }

    fn words(&mut self, face: Face, value: &str, width: Option<f32>) -> Rc<Words> {
        let family = match face {
            Label | Bold | Italic | Fine => "Liberation Sans Narrow",
            Answer | Small => {
                "Liberation Sans, Noto Sans Arabic, Noto Sans Hebrew, Noto Sans CJK SC, Noto Emoji"
            }
            Signature => {
                "Pinyon Script, Liberation Sans, Noto Sans Arabic, Noto Sans Hebrew, Noto Sans CJK SC, Noto Emoji"
            }
        };
        let size = match face {
            Label | Bold | Italic => 11.04,
            Fine => 10.08,
            Answer => 10.3,
            Small => 8.5,
            Signature => 20.0,
        };
        let mut builder = self
            .layout
            .ranged_builder(&mut self.fonts, value, 1.0, false);
        builder.push_default(StyleProperty::FontFamily(family.into()));
        builder.push_default(StyleProperty::FontSize(size));
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        match face {
            Bold => builder.push_default(StyleProperty::FontWeight(FontWeight::BOLD)),
            Italic | Fine => builder.push_default(StyleProperty::FontStyle(FontStyle::Italic)),
            _ => {}
        }
        let mut layout = builder.build(value);
        layout.break_all_lines(width);
        Rc::new(Words {
            value: value.to_owned(),
            layout,
        })
    }

    fn text(&mut self, face: Face, x: f32, y: f32, value: &str) {
        let words = self.words(face, value, None);
        self.sheet.line(x, y, &words, 0);
    }

    fn title(&mut self) {
        let title = self.words(Bold, TITLE, None);
        self.sheet
            .line((612.0 - title.layout.width()) / 2.0, 54.0, &title, 0);
    }

    fn room(&mut self, height: f32) {
        if self.y + height > BOTTOM {
            self.pages.push(std::mem::take(&mut self.sheet));
            self.title();
            self.y = 80.0;
        }
    }

    fn header(&mut self, w: &ConductWriteup, day: &str) {
        self.title();
        let row = &w.row;
        let mut names = row.supervisor_name.split_whitespace();
        let first = names.next().unwrap_or_default();
        let short = match names.next_back().and_then(|s| s.chars().next()) {
            Some(initial) => format!("{first} {initial}."),
            None => first.to_owned(),
        };
        let employee = self.words(Answer, &row.person_name, Some(133.0));
        let supervisor = self.words(Answer, &short, Some(79.0));
        self.y = 79.5;
        self.text(Bold, LEFT, self.y, "Employee:");
        self.text(Bold, 288.2, self.y, "Supervisor:");
        self.text(Bold, 432.5, self.y, "Date:");
        self.text(Answer, 458.5, self.y, day);
        self.sheet.rule(455.5, 517.3, self.y + 2.6);
        for line in 0..employee.layout.len().max(supervisor.layout.len()) {
            self.room(3.0);
            if line < employee.layout.len() {
                self.sheet.line(125.9, self.y, &employee, line);
                self.sheet.rule(120.0, 259.9, self.y + 2.6);
            }
            if line < supervisor.layout.len() {
                self.sheet.line(345.6, self.y, &supervisor, line);
                self.sheet.rule(340.6, 425.9, self.y + 2.6);
            }
            self.y += 15.0;
        }

        self.room(105.0);
        self.y += 10.5;
        self.text(Bold, LEFT, self.y, "Type of Corrective Action*");
        for (tier, name) in [
            (ConductTier::Verbal, "Verbal Warning"),
            (ConductTier::Written, "Written Warning"),
            (ConductTier::Final, "Final Written Warning"),
        ] {
            self.y += 12.7;
            if let Some(rect) = Rect::from_xywh(73.6, self.y - 7.6, 7.6, 7.6) {
                self.sheet.rules.push_rect(rect);
            }
            if row.tier == tier {
                self.text(Answer, 74.0, self.y, "X");
            }
            self.text(Label, 84.7, self.y, name);
        }
        if row.tier == ConductTier::Final {
            let note = match row.final_kind {
                Some(ConductFinalKind::Suspension) => format!(
                    "w/ {} suspension",
                    row.suspension.as_deref().unwrap_or_default()
                ),
                Some(ConductFinalKind::Investigation) => "pending further investigation".to_owned(),
                None => String::new(),
            };
            let words = self.words(Small, &note, Some(360.0));
            for i in 0..words.layout.len() {
                if i > 0 {
                    self.y += 12.0;
                    self.room(1.0);
                }
                self.sheet.line(176.0, self.y, &words, i);
            }
        }

        self.y += 25.5;
        self.room(26.0);
        self.text(Fine, LEFT, self.y, "* Notwithstanding the types of corrective action listed above or any stated progressive discipline policy, the company reserves");
        self.text(Fine, LEFT, self.y + 11.5, "the right to take any disciplinary action (up to and including employment termination) at any time as determined by the company");
        self.text(Fine, LEFT, self.y + 23.1, "to be appropriate to address unsatisfactory performing, misconduct, or other violation of company policy or job expectations.");
        self.y += 47.5;
    }

    fn section(&mut self, number: &str, heading: &str, value: &str) {
        self.room(43.0);
        self.text(Bold, LEFT, self.y, number);
        self.text(Bold, 90.5, self.y, heading);
        let words = self.answer(value, 90.6);
        self.ruled(90.6, &words, 4);
        self.y += 24.0;
    }

    /// Keep the breaks between paragraphs without printing pages of empty lines.
    fn answer(&mut self, value: &str, left: f32) -> Rc<Words> {
        let text = value
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        self.words(Answer, &text, Some(RIGHT - left - 3.0))
    }

    /// Each answer keeps at least the printed form's number of lines.
    fn ruled(&mut self, left: f32, words: &Rc<Words>, minimum: usize) {
        self.y += 20.0;
        for i in 0..words.layout.len().max(minimum) {
            if i > 0 {
                self.y += SPACING;
            }
            self.room(1.0);
            self.sheet.rule(left, RIGHT, self.y);
            if i < words.layout.len() {
                self.sheet.line(left + 1.5, self.y - 3.5, words, i);
            }
        }
    }

    fn supervisor(&mut self, name: &str, day: &str) {
        let signature = self.words(Signature, name, Some(365.0));
        self.room(77.0 + 25.0 * signature.layout.len().saturating_sub(1) as f32);
        self.text(Bold, LEFT, self.y, "4.");
        self.text(
            Bold,
            93.0,
            self.y,
            "Consequences of failure to improve performance or corrective behavior:",
        );
        self.text(Italic, 90.5, self.y + 24.7, "Failure to comply with this corrective action, or otherwise meet job expectations (including compliance with");
        self.text(Italic, 90.5, self.y + 37.4, "company policy) may result in further disciplinary action up to and including termination of employment.");
        self.y += 63.3;
        for i in 0..signature.layout.len() {
            if i > 0 {
                self.y += 25.0;
            }
            self.room(14.0);
            self.sheet.line(80.5, self.y - 4.0, &signature, i);
        }
        self.text(Answer, 458.0, self.y - 2.6, day);
        self.sheet.rule(LEFT, 518.3, self.y);
        self.text(Label, LEFT, self.y + 13.5, "Supervisor Signature");
        self.text(Label, 468.3, self.y + 13.5, "Date");
        self.y += 42.5;
    }

    fn employee(&mut self, response: Option<&Response<'_>>) -> Result<()> {
        let mut typed = None;
        if let Some(r) = response.filter(|r| !r.refused) {
            if r.typed.is_empty() {
                if r.strokes.iter().all(Vec::is_empty) {
                    return Err(failed());
                }
            } else {
                let name = r.typed.split_whitespace().collect::<Vec<_>>().join(" ");
                if name.is_empty() {
                    return Err(failed());
                }
                let compact = self.words(Signature, &name, Some(135.0));
                typed = Some(if compact.layout.len() == 1 {
                    (compact, false)
                } else {
                    (self.words(Signature, &name, Some(365.0)), true)
                });
            }
        }
        // A long signature gets the whole line below the acknowledgement.
        let extra = match &typed {
            Some((words, true)) => 26.0 * words.layout.len().saturating_sub(1) as f32,
            _ => 0.0,
        };
        let height = 44.0 + extra + if response.is_some() { 26.0 } else { 14.0 };
        let comments = self.answer(response.map_or("", |r| r.comments), LEFT);
        let lines = comments.layout.len().max(3);
        self.room((20.0 + SPACING * (lines - 1) as f32 + height).min(BOTTOM - 80.0));
        self.text(Bold, LEFT, self.y, "Employee comments:");
        self.ruled(LEFT, &comments, lines);
        self.room(height);
        self.y += 44.0;
        if response.is_some_and(|r| r.refused) {
            self.text(Bold, LEFT, self.y - 2.0, "Refused to Sign");
        } else {
            let wide = matches!(typed, Some((_, true)));
            self.text(
                Label,
                LEFT,
                self.y - if wide { 29.0 } else { 2.0 },
                "I have received, read, and understand the above statement:",
            );
            let left = if wide { LEFT } else { 313.3 };
            if let Some((words, _)) = typed {
                for i in 0..words.layout.len() {
                    if i > 0 {
                        self.y += 26.0;
                    }
                    self.sheet.line(left + 7.0, self.y - 4.0, &words, i);
                }
            } else if let Some(r) = response {
                self.sheet.signature(self.y, r.strokes);
            }
            self.sheet.rule(left, 538.9, self.y);
            self.text(Label, left + 11.2, self.y + 13.5, "Employee Signature");
        }
        self.text(Label, 468.3, self.y + 13.5, "Date");
        if let Some(r) = response {
            self.text(Answer, 465.0, self.y - 2.6, &printed(r.day)?);
            let method = if r.refused {
                ""
            } else if r.typed.is_empty() {
                "Drawn signature  ·  "
            } else {
                "Typed signature  ·  "
            };
            self.text(
                Small,
                LEFT,
                self.y + 26.0,
                &format!("{method}{}  ·  {}", r.channel, r.at),
            );
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<u8>> {
        self.pages.push(std::mem::take(&mut self.sheet));
        let mut document = Document::new();
        let mut fonts = HashMap::new();
        let count = self.pages.len();
        for i in 0..count {
            if count > 1 {
                let number = self.words(Small, &format!("{} / {count}", i + 1), None);
                self.pages[i].line(RIGHT - number.layout.width(), 54.0, &number, 0);
            }
        }
        for sheet in self.pages {
            let mut page =
                document.start_page_with(PageSettings::from_wh(612.0, 792.0).ok_or_else(failed)?);
            let mut surface = page.surface();
            for (point, words, line) in sheet.lines {
                words.draw(&mut surface, &mut fonts, point, line)?;
            }
            for (path, width) in [(sheet.rules, 0.65), (sheet.ink, 1.2)] {
                if let Some(path) = path.finish() {
                    surface.set_stroke(Some(Stroke {
                        width,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    }));
                    surface.draw_path(&path);
                }
            }
        }
        document.finish().map_err(|_| failed())
    }
}

#[derive(Default)]
struct Sheet {
    lines: Vec<(Point, Rc<Words>, usize)>,
    rules: PathBuilder,
    ink: PathBuilder,
}

impl Sheet {
    fn line(&mut self, x: f32, y: f32, words: &Rc<Words>, index: usize) {
        self.lines
            .push((Point::from_xy(x, y), words.clone(), index));
    }

    fn rule(&mut self, left: f32, right: f32, y: f32) {
        self.rules.move_to(left, y);
        self.rules.line_to(right, y);
    }

    /// Keep the proportions and pen lifts of the 300 by 100 signing pad. Round caps
    /// make a single tap visible too. No image, path or PDF syntax comes from the client.
    fn signature(&mut self, baseline: f32, strokes: &[Vec<[u16; 2]>]) {
        let point = |[x, y]: [u16; 2]| {
            (
                334.0 + f32::from(x.min(300)) * 0.36,
                baseline - 39.0 + f32::from(y.min(100)) * 0.36,
            )
        };
        for stroke in strokes {
            if let Some(&first) = stroke.first() {
                let (x, y) = point(first);
                self.ink.move_to(x, y);
                for &p in stroke {
                    let (x, y) = point(p);
                    self.ink.line_to(x, y);
                }
            }
        }
    }
}

struct Words {
    value: String,
    layout: Layout<()>,
}

impl Words {
    /// Use the same shaped glyphs for fitting and printing. Each carries its source
    /// range so a reader can select and search the original Unicode text.
    fn draw(
        &self,
        surface: &mut Surface<'_>,
        fonts: &mut HashMap<u64, Font>,
        mut at: Point,
        index: usize,
    ) -> Result<()> {
        let line = self.layout.get(index).ok_or_else(failed)?;
        for run in line.runs() {
            let (bytes, id) = run.font().data.clone().into_raw_parts();
            let font = match fonts.entry(id) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(Font::new(bytes.into(), run.font().index).ok_or_else(failed)?)
                }
            };
            let size = run.font_size();
            let mut glyphs = Vec::<KrillaGlyph>::new();
            for cluster in run.visual_clusters() {
                if cluster.is_hard_line_break() || cluster.is_ligature_continuation() {
                    continue;
                }
                // A ligature spans consecutive characters in logical order, even
                // when the glyphs are drawn from right to left.
                let mut range = cluster.text_range();
                if cluster.is_ligature_start() {
                    let mut next = cluster.next_logical();
                    while let Some(c) = next.filter(|c| c.is_ligature_continuation()) {
                        range.end = c.text_range().end;
                        next = c.next_logical();
                    }
                }
                for glyph in cluster.glyphs() {
                    glyphs.push(KrillaGlyph::new(
                        GlyphId::new(glyph.id),
                        glyph.advance / size,
                        glyph.x / size,
                        glyph.y / size,
                        0.0,
                        range.clone(),
                        None,
                    ));
                }
            }
            if !glyphs.is_empty() {
                surface.draw_glyphs(at, &glyphs, font.clone(), &self.value, size, false);
            }
            at.x += run.advance();
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/backend/pdf.rs"]
mod tests;
