//! The Lisp of the manual's examples: it reads, and what it calls is there.
//!
//! What an example does is tried when it is written. This is for the function
//! renamed or taken away after that.
//!
//! Design: `doc/architettura-editor.typ, <test-documentazione>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::tests::shipped::{load_default_modules, man_pages};
    use risp::{LispExp, Parser, eval};
    use std::collections::BTreeSet;

    type Ctx = EditorState<GapBuffer>;

    /// How far in an example is written.
    const EXAMPLE_INDENT: &str = "        ";

    /// The page whose entries look like examples and are lists of arguments.
    const FUNCTIONS_PAGE: &str = "functions";

    /// What begins a list that is no call, or is one on purpose, by page.
    const NOT_THERE: &[(&str, &str)] = &[
        // A value of `work-list'.
        ("background", "name"),
        // Lines laid out as the Lisp rule indents them.
        ("indentation", "foo"),
        // Read from plugin.lisp, and never run.
        ("plugins", "define-plugin"),
        // An error, to see how one is written.
        ("repl", "no-such-function"),
    ];

    /// The blocks of TEXT that are Lisp, each with the number of its first
    /// line: lines indented as an example is, up to one that is not, that
    /// begin with a parenthesis and what it calls, or with a comment.
    fn lisp_blocks(text: &str) -> Vec<(usize, String)> {
        let mut blocks: Vec<(usize, String)> = Vec::new();
        let mut inside = false;
        for (index, line) in text.lines().enumerate() {
            let indented = line.starts_with(EXAMPLE_INDENT);
            if indented && !inside {
                blocks.push((index + 1, String::new()));
            }
            if indented && let Some((_, block)) = blocks.last_mut() {
                block.push_str(line);
                block.push('\n');
            }
            inside = indented;
        }
        blocks.retain(|(_, block)| {
            let mut chars = block.trim_start().chars();
            match chars.next() {
                Some(';') => true,
                Some('(') => chars.next().is_some_and(|c| !c.is_whitespace()),
                _ => false,
            }
        });
        blocks
    }

    /// The expressions of BLOCK, or why it does not read.
    fn read(block: &str) -> Result<Vec<LispExp<Ctx>>, String> {
        // One form around them, whose end is not an error as the text's is.
        match Parser::new(&format!("(progn {block}\n)")).next() {
            Ok(LispExp::Form(items)) => Ok(items[1..].to_vec()),
            other => Err(format!("{other:?}")),
        }
    }

    /// The elements of LIST from FROM on, none when it is no list.
    fn elements(list: Option<&LispExp<Ctx>>, from: usize) -> &[LispExp<Ctx>] {
        match list {
            Some(LispExp::Form(items)) => items.get(from..).unwrap_or_default(),
            _ => &[],
        }
    }

    /// The names the expressions of a page call, and those they define.
    #[derive(Default)]
    struct Names {
        called: BTreeSet<String>,
        defined: BTreeSet<String>,
    }

    impl Names {
        fn all(&mut self, expressions: &[LispExp<Ctx>]) {
            let mut value = false;
            for expression in expressions {
                // What follows => is what the expression before it returns.
                if !std::mem::take(&mut value) {
                    self.one(expression);
                }
                value = matches!(expression, LispExp::Symbol(name) if name.as_str() == "=>");
            }
        }

        /// Adds the names of EXPRESSION and of those in it that it evaluates.
        fn one(&mut self, expression: &LispExp<Ctx>) {
            let LispExp::Form(items) = expression else {
                return;
            };
            let Some(LispExp::Symbol(head)) = items.first() else {
                return;
            };
            self.called.insert(head.to_string());
            let from = |index: usize| items.get(index..).unwrap_or_default();
            match head.as_str() {
                "quote" | "function" | "quasiquote" | "defmacro" | "use-package" => {}
                "lambda" => self.all(from(2)),
                "let" | "let*" => {
                    for binding in elements(items.get(1), 0) {
                        self.all(elements(Some(binding), 1));
                    }
                    self.all(from(2));
                }
                "dolist" | "dotimes" => {
                    self.all(elements(items.get(1), 1));
                    self.all(from(2));
                }
                "cond" => {
                    for clause in from(1) {
                        self.all(elements(Some(clause), 0));
                    }
                }
                "condition-case" => {
                    self.all(from(2).get(..1).unwrap_or_default());
                    for handler in from(3) {
                        self.all(elements(Some(handler), 1));
                    }
                }
                // After the name, the parameters and what a command asks for,
                // or the type of what a kernel returns.
                "defun" => self.all(from(3)),
                "defcommand" | "defkernel" => self.all(from(4)),
                "define-key" | "add-hook" | "remove-hook" => {
                    self.all(from(1));
                    if let Some(LispExp::Symbol(name)) = elements(items.get(3), 1).first() {
                        self.called.insert(name.to_string());
                    }
                }
                _ => self.all(from(1)),
            }
            // (defun NAME ...), or (define-kbd-macro 'NAME ...).
            if head.starts_with("def") {
                let name = match items.get(1) {
                    Some(quoted @ LispExp::Form(_)) => elements(Some(quoted), 1).first(),
                    plain => plain,
                };
                if let Some(LispExp::Symbol(name)) = name {
                    self.defined.insert(name.to_string());
                }
            }
        }
    }

    #[test]
    fn the_lisp_of_the_examples_reads_and_calls_what_is_there() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        load_default_modules(&env, &ctx);
        let is_there = |name: &str| {
            let form = Parser::new(&format!("(fboundp (intern \"{name}\"))"))
                .next()
                .expect("the form parses");
            eval(&form, env.clone(), &ctx).is_ok_and(|answer| answer.is_truthy())
        };
        let mut count = 0;
        let mut wrong = Vec::new();
        let mut excused = BTreeSet::new();
        for (page, text) in man_pages() {
            if page == FUNCTIONS_PAGE {
                continue;
            }
            let mut names = Names::default();
            for (line, block) in lisp_blocks(&text) {
                count += 1;
                match read(&block) {
                    Ok(expressions) => names.all(&expressions),
                    Err(why) => wrong.push(format!("{page}, line {line}: {why}")),
                }
            }
            for name in names.called.difference(&names.defined) {
                // One's own, one that stands for any, as (START END), and the
                // comma of a line of prose.
                let stands_for_any = name.chars().any(|c| c.is_ascii_uppercase());
                if name.starts_with("my-") || stands_for_any || name == "unquote" {
                    continue;
                }
                if let Some(pair) = NOT_THERE
                    .iter()
                    .find(|(on, what)| *on == page && *what == name.as_str())
                {
                    excused.insert(*pair);
                } else if !is_there(name) {
                    wrong.push(format!("{page}: no function {name}"));
                }
            }
        }
        assert!(count > 500, "the examples are not being found: {count}");
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        let stale: Vec<_> = NOT_THERE
            .iter()
            .filter(|pair| !excused.contains(pair))
            .collect();
        assert!(stale.is_empty(), "in no example any more: {stale:?}");
    }
}
