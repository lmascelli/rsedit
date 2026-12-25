//! The page `functions`, every name the manual documents with the first
//! sentence of its documentation. Its entries are a copy: they are made here
//! from the pages and the docstrings, and the page must hold the same.
//!
//! With `MAN_BLESS=1` the test writes them into the page instead.
//!
//! Design: `doc/architettura-editor.typ, <test-documentazione>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::tests::shipped::{
        ManPage, categorized_man_pages, load_default_modules, man_directory, man_page,
    };
    use risp::{Env, LispExp, Parser, eval};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const BLESS_ENV: &str = "MAN_BLESS";
    /// Where the lines of a page end.
    const PAGE_WIDTH: usize = 78;
    const ENTRY_INDENT: &str = "        ";
    const SENTENCE_INDENT: &str = "            ";
    /// Where a call goes on when it does not fit on one line.
    const CALL_INDENT: &str = "                ";
    /// How long a sentence is kept whole, in characters: two lines.
    const WHOLE_SENTENCE: usize = 2 * (PAGE_WIDTH - SENTENCE_INDENT.len());

    /// What the editor says about a name.
    struct About {
        kind: String,
        keys: String,
        doc: String,
    }

    fn about(name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> About {
        let source = format!(
            r#"(let* ((symbol (intern "{name}"))
                      (macro (help--macro-doc symbol))
                      (doc (function-doc symbol)))
                 (cond (macro (list "macro" "" (nth 1 macro)))
                       (doc (list (if (commandp symbol) "command" "function")
                                  (string-join (where-is symbol) " ")
                                  (help--doc-body "{name}" doc)))
                       (t (list "variable" "" (variable-doc symbol)))))"#
        );
        let form = Parser::new(&source).next().expect("the form parses");
        let answer = eval(&form, env.clone(), ctx).unwrap_or_else(|why| panic!("{name}: {why:?}"));
        let mut parts = answer.iter().map(|part| match part {
            LispExp::String(text) => text.to_string(),
            other => panic!("{name} has no documentation: {other:?}"),
        });
        let mut part = || parts.next().expect("a kind, the keys and a docstring");
        let about = About {
            kind: part(),
            keys: part(),
            doc: part(),
        };
        assert!(
            !about.doc.starts_with("Undocumented"),
            "{name} has no documentation"
        );
        about
    }

    /// Whether the word WORD of a docstring is the last of its sentence.
    fn ends_sentence(word: &str) -> bool {
        // Not by what follows: a sentence may begin with nil or a key's name.
        // Nor by the full stop alone, for . and .. are directories.
        let bare = word.trim_end_matches(['\'', '"', ')']);
        bare.ends_with('.')
            && bare.trim_end_matches('.').len() + 1 == bare.len()
            && bare.len() > 1
            && !matches!(bare.trim_start_matches('('), "i.e." | "e.g." | "etc.")
    }

    /// The first sentence of DOC, or, where that takes more than two lines,
    /// as many of its clauses as fit in them, and at least the first: up to a
    /// semicolon, or to the first colon.
    fn summary(doc: &str) -> String {
        let paragraph = doc.trim().split("\n\n").next().unwrap_or_default();
        let mut words = Vec::new();
        for word in paragraph.split_whitespace() {
            words.push(word);
            if ends_sentence(word) {
                break;
            }
        }
        let sentence = words.join(" ");
        // What a colon introduces is in the next paragraph, and left out.
        if let Some(before) = sentence.strip_suffix(':') {
            return format!("{before}.");
        }
        if sentence.chars().count() <= WHOLE_SENTENCE {
            return sentence;
        }
        let mut cut = None;
        for (at, mark) in sentence.match_indices([':', ';']) {
            let before = &sentence[..at];
            if cut.is_some() && before.chars().count() >= WHOLE_SENTENCE {
                break;
            }
            // A clause, and not the inside of a parenthesis or of a string.
            if sentence[at + 1..].starts_with(' ')
                && before.matches('(').count() == before.matches(')').count()
                && before.matches('"').count() % 2 == 0
            {
                cut = Some(before);
                if mark == ":" {
                    break;
                }
            }
        }
        match cut {
            Some(before) => format!("{before}."),
            None => sentence,
        }
    }

    /// TEXT broken between words into lines, the first beginning with INDENT
    /// and those after it with REST.
    fn wrapped(text: &str, indent: &str, rest: &str) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = indent.to_string();
        let mut begins = true;
        for word in text.split_whitespace() {
            if !begins {
                if line.chars().count() + 1 + word.chars().count() > PAGE_WIDTH {
                    lines.push(std::mem::replace(&mut line, rest.to_string()));
                } else {
                    line.push(' ');
                }
            }
            line.push_str(word);
            begins = false;
        }
        lines.push(line);
        lines
    }

    /// The entry of the name the SYNOPSIS line CALL lists: the call, at the
    /// end of the line what runs it, and what it does below.
    fn entry(call: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let name = call.trim_start_matches('(').split([' ', ')']).next();
        let about = about(name.expect("a name"), env, ctx);
        let runs = match (about.kind.as_str(), about.keys.as_str()) {
            ("command", "") => "M-x",
            ("command", keys) => keys,
            ("macro", _) => "macro",
            _ => "",
        };
        let mut lines = wrapped(call, ENTRY_INDENT, CALL_INDENT);
        if !runs.is_empty() {
            let call = lines.last_mut().expect("the line the call ends on");
            let used = call.chars().count();
            if used + 2 + runs.chars().count() <= PAGE_WIDTH {
                call.push_str(&format!("{runs:>width$}", width = PAGE_WIDTH - used));
            } else {
                lines.push(format!("{runs:>PAGE_WIDTH$}"));
            }
        }
        lines.extend(wrapped(
            &summary(&about.doc),
            SENTENCE_INDENT,
            SENTENCE_INDENT,
        ));
        lines.join("\n") + "\n"
    }

    /// The names a page's SYNOPSIS lists, each as it is called there.
    fn synopsis(page: &ManPage) -> Vec<&str> {
        page.text
            .lines()
            .skip_while(|line| *line != "SYNOPSIS")
            .skip(1)
            .take_while(|line| line.is_empty() || line.starts_with(' '))
            .map(str::trim)
            // How the editor is started from a shell, on the page `server`.
            .filter(|line| !line.is_empty() && !line.starts_with("rsedit "))
            .collect()
    }

    /// The part of the page made here: a section for each category, with the
    /// pages in the order the index has them.
    fn entries(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let pages: BTreeMap<String, ManPage> = categorized_man_pages()
            .into_iter()
            .map(|page| (page.name.clone(), page))
            .collect();
        let index = man_page("index");
        let mut out = String::new();
        let mut heading = "";
        let mut category = String::new();
        for line in index.lines() {
            if !line.starts_with(' ') && !line.is_empty() {
                heading = line;
                continue;
            }
            let Some(page) = line
                .strip_prefix(ENTRY_INDENT)
                .and_then(|entry| entry.split(' ').next())
                .and_then(|name| pages.get(name))
                .filter(|page| page.category.to_uppercase() == heading)
            else {
                continue;
            };
            let calls = synopsis(page);
            if calls.is_empty() {
                continue;
            }
            if category != page.category {
                category = page.category.clone();
                out.push_str(&format!("{heading}\n"));
            }
            out.push_str(&format!("    On the `{}' page:\n\n", page.name));
            for call in calls {
                out.push_str(&entry(call, env, ctx));
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn the_functions_page_says_what_the_synopses_and_the_docstrings_say() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        load_default_modules(&env, &ctx);
        // The keys are those of any buffer: none a major mode adds.
        ctx.with_current_buffer_mut(|buf| buf.current_mode = "fundamental-mode".to_string());
        let entries = entries(&env, &ctx);
        let page = man_page("functions");
        let (before, rest) = page
            .split_once("\nSTART\n")
            .expect("the first category's section");
        let (_, after) = rest.split_once("\nSEE ALSO\n").expect("SEE ALSO");
        // What the page explains the entries with are entries.
        for line in before.lines() {
            let sample = line
                .strip_prefix(ENTRY_INDENT)
                .and_then(|line| line.split("  ").next())
                .filter(|sample| !sample.is_empty());
            if let Some(sample) = sample {
                let is_one = entries.lines().any(|line| {
                    line.strip_prefix(ENTRY_INDENT)
                        .and_then(|entry| entry.strip_prefix(sample))
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
                });
                assert!(is_one, "functions.txt explains {sample}, no entry of its");
            }
        }
        let made = format!("{before}\n{entries}SEE ALSO\n{after}");
        if std::env::var(BLESS_ENV).is_ok_and(|value| !value.is_empty() && value != "0") {
            let path = man_directory().join("reference").join("functions.txt");
            std::fs::write(&path, made).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
            return;
        }
        let differs = page
            .lines()
            .zip(made.lines())
            .position(|(is, should_be)| is != should_be)
            .or_else(|| (page != made).then(|| page.lines().count().min(made.lines().count())));
        if let Some(at) = differs {
            panic!(
                "functions.txt, line {}, is\n  {}\nand should be\n  {}\nTo write the page again:\n  \
                 {BLESS_ENV}=1 cargo test -p rsedit_core --lib functions_page",
                at + 1,
                page.lines().nth(at).unwrap_or_default(),
                made.lines().nth(at).unwrap_or_default(),
            );
        }
    }

    #[test]
    fn a_summary_is_a_sentence_or_the_beginning_of_a_long_one() {
        assert_eq!(summary("Move point. Return nil."), "Move point.");
        assert_eq!(
            summary("Read `a' and\nstop.\n\nMore."),
            "Read `a' and stop."
        );
        assert_eq!(summary("Give t, i.e. true. More."), "Give t, i.e. true.");
        assert_eq!(
            summary("List all, . and .. included. nil."),
            "List all, . and .. included."
        );
        assert_eq!(
            summary("What it does, one of:\n\n  a\n  b"),
            "What it does, one of."
        );
        let several = "a word or two; ".repeat(12);
        let long = format!("Say it: {several}and more.");
        assert_eq!(summary(&long), "Say it.");
        let long = format!("{several}and more.");
        let cut = summary(&long);
        assert!(
            cut.ends_with("two.") && cut.chars().count() <= WHOLE_SENTENCE,
            "{cut}"
        );
        assert!(cut.chars().count() > WHOLE_SENTENCE / 2, "{cut}");
        let nowhere = format!("Say (one: {}).", "or two ".repeat(20).trim_end());
        assert_eq!(
            summary(&nowhere),
            nowhere,
            "nothing is cut in a parenthesis"
        );
    }
}
