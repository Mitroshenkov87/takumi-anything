//! What a builder is shown of a command's output: the start and the end, with what was left out
//! in between said in one line, so a long build log never fills a model's context and the model
//! never needs `tail` or `head` (which cmd.exe doesn't have). Also the one-line hint for a native
//! toolchain that can't be fixed from inside the project (a GNU Rust toolchain without `dlltool`).

/// Lines kept from the start of a long output (what ran, the first error's context).
const HEAD_LINES: usize = 10;
/// Bytes kept from the start of a long output.
const HEAD_BYTES: usize = 1024;
/// Lines kept from the end of a long output (where a build's errors and summary are).
const TAIL_LINES: usize = 50;
/// Bytes kept from the end of a long output.
const TAIL_BYTES: usize = 4096;
/// A line longer than this keeps its start and end (a minified file, a progress bar).
const LONGEST_LINE: usize = 400;

/// `text` as a builder is shown it: line endings made `\n`, and when it's long, its first and last
/// lines with a note in between saying how much was left out. Short output is returned whole.
pub fn trimmed(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = text.lines().map(short_line).collect();
    let total: usize = lines.iter().map(|l| l.len() + 1).sum();
    if total <= HEAD_BYTES + TAIL_BYTES && lines.len() <= HEAD_LINES + TAIL_LINES {
        return lines.join("\n");
    }
    let mut head = 0;
    let mut head_bytes = 0;
    for l in &lines {
        if head >= HEAD_LINES || head_bytes + l.len() + 1 > HEAD_BYTES {
            break;
        }
        head += 1;
        head_bytes += l.len() + 1;
    }
    let mut tail = 0;
    let mut tail_bytes = 0;
    for l in lines[head..].iter().rev() {
        if tail >= TAIL_LINES || tail_bytes + l.len() + 1 > TAIL_BYTES {
            break;
        }
        tail += 1;
        tail_bytes += l.len() + 1;
    }
    let left_out = lines.len() - head - tail;
    let mut out: Vec<String> = lines[..head].to_vec();
    out.push(format!("… [{left_out} lines left out here; the start and the end of the output are shown] …"));
    out.extend_from_slice(&lines[lines.len() - tail..]);
    out.join("\n")
}

/// One line no longer than about [`LONGEST_LINE`] bytes: its start and end around a marker.
fn short_line(line: &str) -> String {
    if line.len() <= LONGEST_LINE {
        return line.to_string();
    }
    let mut start = LONGEST_LINE / 2;
    while !line.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = line.len() - LONGEST_LINE / 3;
    while !line.is_char_boundary(end) {
        end += 1;
    }
    format!("{} … [{} bytes left out] … {}", &line[..start], end - start, &line[end..])
}

/// What to tell the builder and the person when a build failed because the computer's native
/// toolchain is missing a program no change to the project can supply: Rust's GNU toolchain on
/// Windows without MinGW's `dlltool`, `as` or `gcc`, or the MSVC toolchain without Visual Studio's
/// linker. `None` for any other output.
pub fn toolchain_hint(output: &str) -> Option<&'static str> {
    let o = output.to_ascii_lowercase();
    let gnu = (o.contains("dlltool") && (o.contains("program not found") || o.contains("not found") || o.contains("cannot find")))
        || o.contains("linker `x86_64-w64-mingw32-gcc` not found")
        || o.contains("linker `gcc` not found")
        || o.contains("linker `gcc.exe` not found")
        || (o.contains("windows-gnu") && o.contains("error calling") && o.contains("program not found"));
    if gnu {
        return Some(GNU_HINT);
    }
    if o.contains("linker `link.exe` not found") || (o.contains("link.exe") && o.contains("msvc targets depend on the msvc linker")) {
        return Some(MSVC_HINT);
    }
    None
}

/// For [`toolchain_hint`]: Rust's GNU toolchain without MinGW.
pub const GNU_HINT: &str = "This computer's Rust uses the GNU toolchain (windows-gnu), which needs MinGW programs (dlltool, as, gcc) that aren't installed. Nothing in the project can fix this, so stop trying and tell the person: install the MSVC toolchain (Visual Studio Build Tools with the \"Desktop development with C++\" workload, then `rustup default stable-msvc`), or install a MinGW-w64 toolchain and put its bin folder on PATH; then try again. Or start the project again with another stack.";

/// For [`toolchain_hint`]: Rust's MSVC toolchain without Visual Studio's linker.
pub const MSVC_HINT: &str = "This computer's Rust uses the MSVC toolchain, but Visual Studio's linker (link.exe) isn't installed. Nothing in the project can fix this, so stop trying and tell the person: install Visual Studio Build Tools with the \"Desktop development with C++\" workload, then try again. Or start the project again with another stack.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_output_is_kept_whole_with_unix_line_endings() {
        assert_eq!(trimmed("a\r\nb\r\n"), "a\nb");
        assert_eq!(trimmed(""), "");
    }

    /// A long build log keeps its first lines and its last ones (where the errors are), is far
    /// smaller than the log, and says that something was left out.
    #[test]
    fn a_long_log_keeps_its_start_and_end() {
        let log: String = (0..20_000).map(|i| format!("   Compiling crate{i} v0.1.0\n")).collect::<String>() + "error: could not compile `app`\n";
        let out = trimmed(&log);
        assert!(out.len() * 20 < log.len(), "{} of {} bytes kept", out.len(), log.len());
        assert!(out.starts_with("   Compiling crate0 v0.1.0"), "{out}");
        assert!(out.ends_with("error: could not compile `app`"), "{out}");
        assert!(out.contains("lines left out"), "{out}");
    }

    /// One enormous line (minified output) is cut too, on character boundaries.
    #[test]
    fn one_huge_line_is_cut_in_the_middle() {
        let line = "é".repeat(200_000);
        let out = trimmed(&line);
        assert!(out.len() < 1_000, "{} bytes", out.len());
        assert!(out.contains("bytes left out"));
        let many = format!("{}\n", "ж".repeat(5_000)).repeat(1_000);
        assert!(trimmed(&many).len() < HEAD_BYTES + TAIL_BYTES + 200);
    }

    #[test]
    fn a_missing_gnu_or_msvc_tool_is_named() {
        let gnu = "error: error calling dlltool 'dlltool.exe': program not found\nerror: could not compile `parking_lot_core` (lib)";
        assert_eq!(toolchain_hint(gnu), Some(GNU_HINT));
        assert_eq!(toolchain_hint("error: linker `x86_64-w64-mingw32-gcc` not found"), Some(GNU_HINT));
        assert_eq!(toolchain_hint("error: linker `link.exe` not found\n  = note: program not found"), Some(MSVC_HINT));
        assert_eq!(toolchain_hint("error[E0425]: cannot find value `x` in this scope"), None);
    }
}
