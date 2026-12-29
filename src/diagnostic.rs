use crate::syntax::Error;
use std::fmt::Write;

/// One loaded source file. Positions in the merged program are byte
/// offsets into the concatenation of every segment, so each segment
/// records where it starts.
#[derive(Clone)]
pub struct Segment {
    pub base: usize,
    pub file: String,
    pub source: String,
}

#[derive(Clone, Default)]
pub struct SourceMap {
    pub segments: Vec<Segment>,
}

impl SourceMap {
    pub fn single(file: &str, source: &str) -> Self {
        Self {
            segments: vec![Segment {
                base: 0,
                file: file.into(),
                source: source.into(),
            }],
        }
    }

    fn segment(&self, pos: usize) -> &Segment {
        let i = self
            .segments
            .partition_point(|seg| seg.base <= pos)
            .saturating_sub(1);
        &self.segments[i.min(self.segments.len().saturating_sub(1))]
    }

    pub fn locate(&self, pos: usize) -> (String, usize, usize) {
        if self.segments.is_empty() {
            return (String::new(), 1, 1);
        }
        let seg = self.segment(pos);
        let local = pos.saturating_sub(seg.base).min(seg.source.len());
        let (line, column) = Locations::new(&seg.source).at(local);
        (seg.file.clone(), line, column)
    }
}

pub struct Locations<'a> {
    source: &'a str,
    lines: Vec<usize>,
}

impl<'a> Locations<'a> {
    pub fn new(source: &'a str) -> Self {
        let lines = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(n, _)| n + 1))
            .collect();
        Self { source, lines }
    }

    fn at(&self, pos: usize) -> (usize, usize) {
        let mut pos = pos.min(self.source.len());
        while pos > 0 && !self.source.is_char_boundary(pos) { pos -= 1; }
        let line = self.lines.partition_point(|&start| start <= pos);
        let column = self.source[self.lines[line - 1]..pos].chars().count() + 1;
        (line, column)
    }

    pub fn packed(&self, pos: usize) -> u64 {
        let (line, column) = self.at(pos);
        ((line as u64) << 32) | column as u64
    }
}

/// Runtime locations for a merged multi-file program.
pub struct MapLocations {
    // Line-start index per segment, built once. Rebuilding it per
    // packed() call made emit quadratic in program size.
    segments: Vec<(usize, String, Vec<usize>)>,
}

impl MapLocations {
    pub fn new(map: SourceMap) -> Self {
        let segments = map.segments.into_iter().map(|seg| {
            let lines = std::iter::once(0)
                .chain(seg.source.match_indices('\n').map(|(n, _)| n + 1))
                .collect();
            (seg.base, seg.source, lines)
        }).collect();
        Self { segments }
    }

    pub fn packed(&self, pos: usize) -> u64 {
        if self.segments.is_empty() { return (1u64 << 32) | 1; }
        let i = self.segments.partition_point(|(base, _, _)| *base <= pos).saturating_sub(1);
        let (base, source, lines) = &self.segments[i.min(self.segments.len() - 1)];
        let mut local = pos.saturating_sub(*base).min(source.len());
        while local > 0 && !source.is_char_boundary(local) { local -= 1; }
        let line = lines.partition_point(|&start| start <= local);
        let column = source[lines[line - 1]..local].chars().count() + 1;
        ((line as u64) << 32) | column as u64
    }
}

fn quote(text: &str) -> String {
    let mut s = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\0'..='\x1f' => write!(&mut s, "\\u{:04x}", c as u32).unwrap(),
            _ => s.push(c),
        }
    }
    s.push('"');
    s
}

pub fn render(file: &str, source: &str, error: Error, json: bool) -> String {
    render_map(&SourceMap::single(file, source), error, json)
}

pub fn render_map(map: &SourceMap, error: Error, json: bool) -> String {
    let Error { pos, code, msg } = error;
    let (file, line, column) = map.locate(pos);
    let file = file.as_str();
    if json {
        format!(
            r#"{{"file":{},"line":{line},"column":{column},"code":"{code}","message":{}}}"#,
            quote(file),
            quote(&msg)
        )
    } else {
        format!("{file}:{line}:{column} {code} {msg}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_columns_and_json_escaping() {
        let source = "one\n🍌 x";
        let err = Error::new(source.len() - 1, "E99", "a\t\"b\"");
        assert_eq!(
            render("a\\b.gw", source, err, true),
            r#"{"file":"a\\b.gw","line":2,"column":3,"code":"E99","message":"a\u0009\"b\""}"#
        );
    }
}
