//! A page of the screen as an SVG picture for the manual: a small terminal window, cut to the rows
//! and columns the page uses.

use std::fmt::Write;

use drydock::screen::Screen;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Cell;
use ratatui::style::{Color, Modifier};

// A cell, and the room around the page.
const WIDE: f64 = 8.4;
const HIGH: f64 = 20.0;
const MARGIN: f64 = 12.0;

// The columns a picture has at least, so that the letters of all of them are of a like size.
const LEAST_COLUMNS: usize = 50;
// What is left of the gap in a header between its title and what it names on the right.
const LEAST_GAP: usize = 3;

// The picture brings its own background, so it reads the same on a light and a dark page.
const STYLE: &str = "\
text{font:14px ui-monospace,SFMono-Regular,Menlo,Consolas,'DejaVu Sans Mono',monospace;fill:#d5dae3;white-space:pre}
.bold{font-weight:bold;fill:#fff}
.dim{fill:#9aa5b5}
path{stroke:#5d6878;fill:none}
rect{fill:#161b24;stroke:#5d6878}";

type Row = Vec<Cell>;

/// The page `screen` shows in a terminal of 80 by 24. What no row uses on the right is cut, and the
/// empty rows above the bottom rule; a key bar wider than the rest goes on in a second line.
pub fn picture(screen: &Screen) -> String {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| screen.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let mut rows: Vec<Row> = (buffer.content.chunks(80)).map(trimmed).collect();

    let bar = rows.pop().unwrap();
    let rule = rows.pop().unwrap();
    while rows.last().is_some_and(Vec::is_empty) {
        rows.pop();
    }
    let header = rows.remove(0);
    let columns = (rows.iter().filter(|row| !is_rule(row)).map(Vec::len))
        .chain([LEAST_COLUMNS, narrowed(&header, 0).len()])
        .max()
        .unwrap();
    rows.insert(0, narrowed(&header, columns));
    rows.push(rule);
    rows.extend(broken_bar(&bar, columns));
    for row in rows.iter_mut().filter(|row| is_rule(row)) {
        row.truncate(columns);
    }
    svg(&rows, columns)
}

fn trimmed(row: &[Cell]) -> Row {
    let end = (row.iter().rposition(|cell| cell.symbol() != " ")).map_or(0, |last| last + 1);
    row[..end].to_vec()
}

fn is_rule(row: &Row) -> bool {
    !row.is_empty() && row.iter().all(|cell| cell.symbol() == "─")
}

// The words of a row that stand two spaces or more apart: where each starts, and where it ends.
fn parts(row: &Row) -> Vec<(usize, usize)> {
    let mut parts: Vec<(usize, usize)> = Vec::new();
    for (at, cell) in row.iter().enumerate() {
        if cell.symbol() == " " {
            continue;
        }
        match parts.last_mut() {
            Some((_, end)) if at <= *end + 1 => *end = at + 1,
            _ => parts.push((at, at + 1)),
        }
    }
    parts
}

// The header with its last part moved left to end at `columns`, or as near to it as there is room.
fn narrowed(header: &Row, columns: usize) -> Row {
    let parts = parts(header);
    let [.., (_, left), (right, end)] = parts[..] else {
        return header.clone();
    };
    let most = right - left;
    let gap = (columns.saturating_sub(left + end - right)).clamp(LEAST_GAP.min(most), most);
    let mut row = header[..left + gap].to_vec();
    row.extend_from_slice(&header[right..end]);
    row
}

// The key bar in lines of at most `columns`, broken between two keys.
fn broken_bar(bar: &Row, columns: usize) -> Vec<Row> {
    let mut lines: Vec<Row> = Vec::new();
    let mut before = 0;
    for (start, end) in parts(bar) {
        match lines.last_mut() {
            Some(line) if line.len() + end - before <= columns => {
                line.extend_from_slice(&bar[before..end]);
            }
            _ => {
                let mut line = vec![Cell::default(); 2];
                line.extend_from_slice(&bar[start..end]);
                lines.push(line);
            }
        }
        before = end;
    }
    lines
}

// The strokes of a character that lines are made of, which have to meet in any font: from the
// middle of the cell to its left, right, top and bottom.
fn strokes(symbol: &str) -> Option<[bool; 4]> {
    match symbol {
        "─" => Some([true, true, false, false]),
        "│" => Some([false, false, true, true]),
        "├" => Some([false, true, true, true]),
        "└" => Some([false, true, true, false]),
        other => {
            let drawn = other
                .chars()
                .any(|c| ('\u{2500}'..='\u{259f}').contains(&c));
            assert!(!drawn, "{other} needs its strokes here");
            None
        }
    }
}

fn svg(rows: &[Row], columns: usize) -> String {
    let width = columns as f64 * WIDE + 2.0 * MARGIN;
    let height = rows.len() as f64 * HIGH + 2.0 * MARGIN;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" viewBox=\"0 0 {width:.1} {height:.1}\">\n<style>\n{STYLE}\n</style>\n<rect x=\".5\" y=\".5\" width=\"{:.1}\" height=\"{:.1}\" rx=\"8\"/>\n",
        width - 1.0,
        height - 1.0
    );
    for (y, row) in rows.iter().enumerate() {
        let top = MARGIN + y as f64 * HIGH;
        let mut at = 0;
        while at < row.len() {
            let same = |cell: &Cell| {
                strokes(cell.symbol()) == strokes(row[at].symbol())
                    && cell.modifier == row[at].modifier
            };
            let end = row[at..].iter().position(|cell| !same(cell));
            let end = end.map_or(row.len(), |length| at + length);
            match strokes(row[at].symbol()) {
                Some(lines) => stroke(&mut out, lines, at, end, top),
                None => words(&mut out, &row[at..end].to_vec(), at, top),
            }
            at = end;
        }
    }
    out.push_str("</svg>\n");
    out
}

// The cells from `at` to `end`, which all hold the same line character.
fn stroke(out: &mut String, lines: [bool; 4], at: usize, end: usize, top: f64) {
    let [left, right, up, down] = lines;
    let x = |column: usize| MARGIN + column as f64 * WIDE;
    let middle = top + HIGH / 2.0;
    if left && right {
        writeln!(out, "<path d=\"M{:.1} {middle}H{:.1}\"/>", x(at), x(end)).unwrap();
        return;
    }
    for column in at..end {
        let centre = x(column) + WIDE / 2.0;
        let from = if up { top } else { middle };
        let to = if down { top + HIGH } else { middle };
        let mut line = format!("M{centre:.1} {from}V{to}");
        if right {
            write!(line, "M{centre:.1} {middle}H{:.1}", x(column + 1)).unwrap();
        }
        writeln!(out, "<path d=\"{line}\"/>").unwrap();
    }
}

// The words of these cells, which share a style. Each is held to its columns, whatever the width of
// the reader's font.
fn words(out: &mut String, cells: &Row, at: usize, top: f64) {
    let first = &cells[0];
    let class = match first.modifier {
        Modifier::BOLD => " class=\"bold\"",
        Modifier::DIM => " class=\"dim\"",
        other => {
            assert!(other.is_empty(), "{other:?} needs its style here");
            ""
        }
    };
    for (start, end) in parts(cells) {
        let part = &cells[start..end];
        for cell in part {
            let plain = cell.fg == Color::Reset && cell.bg == Color::Reset;
            assert!(plain, "a colour needs its style here");
        }
        let text: String = part.iter().map(Cell::symbol).collect();
        let text = text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        writeln!(
            out,
            "<text{class} x=\"{:.1}\" y=\"{:.1}\" textLength=\"{:.1}\" lengthAdjust=\"spacingAndGlyphs\">{text}</text>",
            MARGIN + (at + start) as f64 * WIDE,
            top + 14.5,
            (end - start) as f64 * WIDE
        )
        .unwrap();
    }
}
