//! The parse-only seam (GitHub #497): a syntax-only reader for
//! ShapeSheet formulas — tokenize and walk the same grammar shape the
//! evaluator's recursive-descent reader walks ([`super::parser`]),
//! but evaluate NOTHING, so the only failures left are genuine syntax
//! failures: an unexpected character, a missing operand, an unbalanced
//! parenthesis, or trailing tokens.
//!
//! This is the reuse seam #361's reference-integrity layer rides
//! (GitHub #497): `ref-formula-parse` reports cells whose formula does
//! not PARSE, which must stay silent on the breadth of formulas the
//! evaluator merely cannot EVALUATE (`THEMEVAL`, `SETF`, … error out
//! of [`super::eval`] by design so callers fall back to the cached
//! value — those are valid Visio, never defects). It cannot share the
//! evaluator's tokenizer: the shipped corpus carries percentage
//! literals (`GUARD(0%)`) the eval lexer rejects as `unexpected char`,
//! and teaching the SHARED lexer `%` would change what `eval`
//! accepts — render behavior — which a validator rule must not move.
//! The syntax reader carries its own value-free tokenizer instead and
//! accepts the suffix, so the two readers' grammar decisions stay the
//! only place they can diverge.
//!
//! [`cell_references`] is the same walk with collection: the
//! identifier atoms that are NOT function calls (no `(` follows) are
//! the formula's cell references — `Width`, `User.Corner`,
//! `Geometry1.X1`, `Sheet.5!Connections.X13`, `ThePage!PageScale` —
//! for `ref-cell-unresolved` to check against the model.

/// The sheet qualifier an ident carries (`Sheet.5!Width`,
/// `ThePage!PageScale`, `TheDoc!User.visTLShowProps`), classified off
/// the same single-token shape the evaluator's lexer keeps (`!` stays
/// inside an ident, Visio's only use of it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetQual {
    /// No qualifier — the reference binds on the formula's own sheet.
    Local,
    /// `ThePage!` — the drawing page's own sheet.
    Page,
    /// `TheDoc!` — the document sheet.
    Doc,
    /// `Sheet.N!` — the shape with ID N on the same page (or, inside a
    /// master part, in that master's tree).
    Sheet(i64),
    /// A `!Path` bound to a computed sheet — `CONTAINERSHEETREF(1,
    /// "Swimlane")!User.X` (the basflo swimlane masters). Which sheet
    /// answers is a composition-time fact no static model carries, so
    /// the unresolved-reference rule skips these rather than guess.
    Dynamic,
}

/// One cell reference a formula carries: the sheet qualifier plus the
/// dotted path after it (`Width`, `User.Corner.Value`,
/// `Connections.X13`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellRef {
    pub sheet: SheetQual,
    pub path: String,
}

/// The syntax-only token: values are irrelevant (a number is `Num`
/// whatever unit suffix it carried), so only strings and identifiers
/// keep text.
#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num,
    Str,
    /// A `{...}` GUID literal — an atom, content irrelevant.
    Guid,
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Amp,
    LParen,
    RParen,
    Comma,
    Bang,
    LBracket,
    RBracket,
    Percent,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// Tokenize a formula for SYNTAX only. Mirrors the evaluator's lexer
/// token shapes ([`super::lex`]) with two deliberate differences:
/// `%` is a valid numeric suffix (Visio percent literals,
/// `THEMEGUARD(IF(User.CStyle=10,60%,0%))` in the shipped corpus), and
/// an unterminated string literal is an ERROR (the eval lexer's
/// silent acceptance is its fallback business; a stray quote is a
/// defect this layer reports).
fn tokenize(s: &str) -> Result<Vec<Tok>, String> {
    let mut toks = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] as char {
            ' ' | '\t' | '\r' | '\n' => i += 1,
            '+' => {
                toks.push(Tok::Plus);
                i += 1;
            }
            '-' => {
                toks.push(Tok::Minus);
                i += 1;
            }
            '*' => {
                toks.push(Tok::Star);
                i += 1;
            }
            '/' => {
                toks.push(Tok::Slash);
                i += 1;
            }
            '^' => {
                toks.push(Tok::Caret);
                i += 1;
            }
            '&' => {
                toks.push(Tok::Amp);
                i += 1;
            }
            '(' => {
                toks.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                toks.push(Tok::RParen);
                i += 1;
            }
            ',' => {
                toks.push(Tok::Comma);
                i += 1;
            }
            // A `!` that did not continue an ident is the postfix
            // sheet-reference operator: `CONTAINERSHEETREF(1,
            // "Swimlane")!User.X` binds the path to the computed sheet
            // (the idents keep an attached `!`, `Sheet.5!Width`, one
            // token like the evaluator's lexer).
            '!' => {
                toks.push(Tok::Bang);
                i += 1;
            }
            '[' => {
                toks.push(Tok::LBracket);
                i += 1;
            }
            ']' => {
                toks.push(Tok::RBracket);
                i += 1;
            }
            // A `%` that did not ride a number (`13%` is one literal)
            // is the postfix percent operator on an expression
            // (`(Width/Sheet.5!Width)*1000)%/10`, the chart masters).
            '%' => {
                toks.push(Tok::Percent);
                i += 1;
            }
            '=' => {
                toks.push(Tok::Eq);
                i += 1;
            }
            '<' if i + 1 < b.len() && matches!(b[i + 1] as char, '>' | '=') => {
                toks.push(if b[i + 1] as char == '>' {
                    Tok::Ne
                } else {
                    Tok::Le
                });
                i += 2;
            }
            '<' => {
                toks.push(Tok::Lt);
                i += 1;
            }
            '>' if i + 1 < b.len() && b[i + 1] as char == '=' => {
                toks.push(Tok::Ge);
                i += 2;
            }
            '>' => {
                toks.push(Tok::Gt);
                i += 1;
            }
            '"' => {
                i += 1;
                let closed = loop {
                    if i >= b.len() {
                        break false;
                    }
                    match b[i] as char {
                        // Visio escapes an in-string quote by DOUBLING
                        // (`""` continues the string) — the dimension
                        // masters' inch pictures (`"\"""`, a picture
                        // ending in an inch mark) close early under
                        // any first-quote rule. The first body quote
                        // with a non-quote next char is the empty
                        // string's close; the same test reads it.
                        '"' => {
                            if i + 1 < b.len() && b[i + 1] as char == '"' {
                                i += 2;
                                continue;
                            }
                            i += 1;
                            break true;
                        }
                        // An entity's first byte; content is
                        // irrelevant — the loop's own advance walks
                        // it.
                        '&' => {}
                        _ => {}
                    }
                    i += 1;
                };
                if !closed {
                    return Err("unterminated string literal".into());
                }
                toks.push(Tok::Str);
            }
            '{' => {
                // A braced GUID literal (`USE({7C0B6A69-…})`, the
                // theme/style reference shape the corpus's Use cells
                // carry): content is irrelevant, the matching `}` is.
                i += 1;
                while i < b.len() && b[i] as char != '}' {
                    i += 1;
                }
                if i >= b.len() {
                    return Err("unterminated '{...}' literal".into());
                }
                i += 1;
                toks.push(Tok::Guid);
            }
            '0'..='9' | '.' => {
                let start = i;
                while i < b.len() && ((b[i] as char).is_ascii_digit() || b[i] as char == '.') {
                    i += 1;
                }
                // A numeric literal needs a digit and at most one
                // decimal point — `.` alone and `1..2` are malformed
                // numbers, not exotic units.
                let mantissa = &s[start..i];
                if mantissa.chars().filter(|c| *c == '.').count() > 1
                    || !mantissa.chars().any(|c| c.is_ascii_digit())
                {
                    return Err(format!("bad number '{mantissa}'"));
                }
                // An exponent is part of the number; a trailing
                // ASCII-alphabetic run or a `%` is the unit suffix
                // (`9.2184E-5`, `0.24PT`, `90DEG`, `60%`).
                if i < b.len() && matches!(b[i] as char, 'E' | 'e') {
                    let mut j = i + 1;
                    if j < b.len() && matches!(b[j] as char, '+' | '-') {
                        j += 1;
                    }
                    if j < b.len() && (b[j] as char).is_ascii_digit() {
                        while j < b.len() && (b[j] as char).is_ascii_digit() {
                            j += 1;
                        }
                        i = j;
                    }
                }
                let after_digits = i;
                while i < b.len() && (b[i] as char).is_ascii_alphabetic() {
                    i += 1;
                }
                // Visio also writes the unit after a SPACE (`1.5 in *
                // 6 + 1 ft`, the SETF example): a bare number followed
                // by whitespace and a KNOWN unit word folds into the
                // same literal. An unknown word stays a separate
                // ident, so unrelated adjacency (`2 Height`) still
                // fails as trailing tokens.
                if i == after_digits {
                    let mut j = i;
                    while j < b.len() && (b[j] as char == ' ' || b[j] as char == '\t') {
                        j += 1;
                    }
                    if j > i && j < b.len() && (b[j] as char).is_ascii_alphabetic() {
                        let u_start = j;
                        while j < b.len() && (b[j] as char).is_ascii_alphabetic() {
                            j += 1;
                        }
                        if is_unit_word(&s[u_start..j]) {
                            i = j;
                        }
                    }
                }
                // A feet-inches compound literal (`8FT 4IN`, the
                // bldcor stair masters): the FT-suffixed number may be
                // followed by a space and an inches term — one value,
                // folded into the same token. The inches term carries
                // the same numeric validation as the first mantissa
                // (`8FT 1..2IN` is malformed) and must be IN-suffixed;
                // anything else stays separate tokens and fails as
                // trailing input.
                if s[i.saturating_sub(2)..i].eq_ignore_ascii_case("FT") {
                    let mut j = i;
                    while j < b.len() && (b[j] as char == ' ' || b[j] as char == '\t') {
                        j += 1;
                    }
                    if j < b.len() && ((b[j] as char).is_ascii_digit() || b[j] as char == '.') {
                        let in_start = j;
                        while j < b.len()
                            && ((b[j] as char).is_ascii_digit() || b[j] as char == '.')
                        {
                            j += 1;
                        }
                        // The inches term carries an exponent like
                        // the first mantissa (`0FT 3.8E-13IN`, the
                        // shipped shprec master).
                        if j < b.len() && matches!(b[j] as char, 'E' | 'e') {
                            let mut k = j + 1;
                            if k < b.len() && matches!(b[k] as char, '+' | '-') {
                                k += 1;
                            }
                            if k < b.len() && (b[k] as char).is_ascii_digit() {
                                while k < b.len() && (b[k] as char).is_ascii_digit() {
                                    k += 1;
                                }
                                j = k;
                            }
                        }
                        let inches = &s[in_start..j];
                        if inches.chars().filter(|c| *c == '.').count() > 1
                            || !inches.chars().any(|c| c.is_ascii_digit())
                        {
                            return Err(format!("bad number '{inches}'"));
                        }
                        let in_suffix_start = j;
                        while j < b.len() && (b[j] as char).is_ascii_alphabetic() {
                            j += 1;
                        }
                        if s[in_suffix_start..j].eq_ignore_ascii_case("IN") {
                            i = j;
                        }
                    }
                }
                if i < b.len() && b[i] as char == '%' {
                    i += 1;
                }
                toks.push(Tok::Num);
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < b.len() {
                    let ch = b[i] as char;
                    // `!` keeps `Sheet.5!User.X` / `ThePage!PageScale`
                    // one token (like the evaluator's lexer); a
                    // trailing `%` is Visio's row-reference
                    // disambiguator (`Prop.Pie3%`, the chart masters)
                    // — an ident continuation here, stripped at
                    // classification.
                    if ch.is_ascii_alphanumeric()
                        || ch == '_'
                        || ch == '.'
                        || ch == '!'
                        || ch == '%'
                    {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let word = &s[start..i];
                if word == "TRUE" || word == "FALSE" {
                    // Boolean literals, like the evaluator's lexer —
                    // never cell references.
                    toks.push(Tok::Num);
                } else {
                    toks.push(Tok::Ident(word.to_string()));
                }
            }
            other => return Err(format!("unexpected char '{other}'")),
        }
    }
    Ok(toks)
}

/// The unit words a numeric literal may carry after a space — the
/// evaluator's own `unit_factor` vocabulary, spelled
/// case-insensitively (`1.5 in * 6 + 1 ft`).
fn is_unit_word(word: &str) -> bool {
    matches!(
        word.to_ascii_uppercase().as_str(),
        "DL" | "DP"
            | "IN"
            | "PZ"
            | "FT"
            | "YD"
            | "MI"
            | "MM"
            | "CM"
            | "M"
            | "KM"
            | "HI"
            | "PT"
            | "PICA"
            | "DEG"
            | "RAD"
            | "PER"
    )
}

/// Classify one ident atom into qualifier + path. An ident that
/// carries a qualifier keeps its full text when the qualifier itself
/// is malformed (`Sheet.X!Width` has no numeric sheet ID — the
/// reference stays one path, which no model sheet resolves, so the
/// unresolved-reference rule reports it with the raw text visible).
fn classify(ident: &str) -> CellRef {
    // The row-reference disambiguator (`Prop.Pie3%` names the row
    // `Pie3`) is not part of the referenced path.
    let ident = ident.strip_suffix('%').unwrap_or(ident);
    if let Some(rest) = ident.strip_prefix("Sheet.") {
        if let Some((id, path)) = rest.split_once('!') {
            if let Ok(n) = id.parse::<i64>() {
                return CellRef {
                    sheet: SheetQual::Sheet(n),
                    path: path.to_string(),
                };
            }
        }
    } else if let Some(path) = ident.strip_prefix("ThePage!") {
        return CellRef {
            sheet: SheetQual::Page,
            path: path.to_string(),
        };
    } else if let Some(path) = ident.strip_prefix("TheDoc!") {
        return CellRef {
            sheet: SheetQual::Doc,
            path: path.to_string(),
        };
    }
    CellRef {
        sheet: SheetQual::Local,
        path: ident.to_string(),
    }
}

/// The grammar walk over the token list, collecting the cell
/// references the atoms carry. The precedence ladder mirrors
/// [`super::parser`]'s exactly — comparisons, `&` concatenation,
/// `+ -`, `* /`, `^`, unary sign, atoms — minus every evaluation.
/// The grammar walk's recursion ceiling. Visio formulas nest a
/// handful of parentheses deep; anything past this is pathological
/// input, not a formula — a 100,000-`(` string must come back as a
/// recoverable syntax error, not a stack overflow (the walk's
/// recursive cycles all funnel through `expr`, `unary`, and `power`).
const MAX_NESTING: usize = 200;

fn walk(toks: &[Tok], refs: &mut Vec<CellRef>) -> Result<(), String> {
    struct Walk<'a> {
        toks: &'a [Tok],
        pos: usize,
        depth: usize,
        refs: &'a mut Vec<CellRef>,
    }
    impl Walk<'_> {
        fn peek(&self) -> Option<&Tok> {
            self.toks.get(self.pos)
        }
        fn bump(&mut self) -> Option<Tok> {
            let t = self.toks.get(self.pos).cloned();
            if t.is_some() {
                self.pos += 1;
            }
            t
        }
        /// Recursion guard on one NESTING level — an opening
        /// parenthesis (parenthesized expression or call argument
        /// list) or one link of a sign/exponent chain. The
        /// precedence-ladder transitions between them cost no depth:
        /// `(((1)))` is nesting 3, not 9.
        fn enter(&mut self) -> Result<(), String> {
            self.depth += 1;
            if self.depth > MAX_NESTING {
                return Err("formula nesting too deep".into());
            }
            Ok(())
        }
        fn expr(&mut self) -> Result<(), String> {
            self.comparison()
        }
        fn comparison(&mut self) -> Result<(), String> {
            self.concat()?;
            while matches!(
                self.peek(),
                Some(Tok::Eq | Tok::Ne | Tok::Lt | Tok::Le | Tok::Gt | Tok::Ge)
            ) {
                self.bump();
                self.concat()?;
            }
            Ok(())
        }
        fn concat(&mut self) -> Result<(), String> {
            self.additive()?;
            while matches!(self.peek(), Some(Tok::Amp)) {
                self.bump();
                self.additive()?;
            }
            Ok(())
        }
        fn additive(&mut self) -> Result<(), String> {
            self.multiplicative()?;
            while matches!(self.peek(), Some(Tok::Plus | Tok::Minus)) {
                self.bump();
                self.multiplicative()?;
            }
            Ok(())
        }
        fn multiplicative(&mut self) -> Result<(), String> {
            self.power()?;
            while matches!(self.peek(), Some(Tok::Star | Tok::Slash)) {
                self.bump();
                self.power()?;
            }
            Ok(())
        }
        fn power(&mut self) -> Result<(), String> {
            self.unary()?;
            if matches!(self.peek(), Some(Tok::Caret)) {
                self.bump();
                // One exponent chain link is one nesting level.
                self.enter()?;
                let r = self.power();
                self.depth -= 1;
                r?;
            }
            Ok(())
        }
        fn unary(&mut self) -> Result<(), String> {
            match self.peek() {
                Some(Tok::Minus | Tok::Plus) => {
                    self.bump();
                    // One sign is one nesting level (`-(−(−1))`).
                    self.enter()?;
                    let r = self.unary();
                    self.depth -= 1;
                    r
                }
                _ => self.atom(),
            }
        }
        fn atom(&mut self) -> Result<(), String> {
            self.primary()?;
            // The postfix operators a reference may carry:
            // `sheetref!Path` binds the path to whatever sheet the
            // primary evaluates to (a computed sheet, never a
            // statically named one); `Cell[n]` is the indexed form
            // (`Fields.Value[2]`, the wall masters' SETF targets).
            loop {
                match self.peek() {
                    Some(Tok::Bang) => {
                        self.bump();
                        match self.bump() {
                            Some(Tok::Ident(name)) => self.refs.push(CellRef {
                                sheet: SheetQual::Dynamic,
                                path: name,
                            }),
                            _ => return Err("expected a cell reference after '!'".into()),
                        }
                    }
                    Some(Tok::LBracket) => {
                        self.bump();
                        match self.bump() {
                            Some(Tok::Num) => {}
                            _ => return Err("expected an index in '[...]'".into()),
                        }
                        match self.bump() {
                            Some(Tok::RBracket) => {}
                            _ => return Err("expected ']' after the index".into()),
                        }
                    }
                    // `(expr)%` — the percent operator on a computed
                    // value.
                    Some(Tok::Percent) => {
                        self.bump();
                    }
                    _ => break,
                }
            }
            Ok(())
        }

        fn primary(&mut self) -> Result<(), String> {
            match self.bump() {
                Some(Tok::Num | Tok::Str | Tok::Guid) => Ok(()),
                Some(Tok::Ident(name)) => {
                    // An ident followed by `(` is a function call —
                    // ANY name (the evaluator's unknown-function error
                    // is semantic, not syntax). Its argument list is
                    // consumed as expressions, empty slots included
                    // (Visio's omitted-argument commas).
                    if matches!(self.peek(), Some(Tok::LParen)) {
                        self.bump();
                        // A call's argument list is one nesting level
                        // (the call's own parentheses).
                        self.enter()?;
                        let r = self.call_args(&name);
                        self.depth -= 1;
                        return r;
                    }
                    // A bare ident is a cell reference — every one,
                    // including the pseudo-names (`TheText`, `ThePage`);
                    // classification against the model is the caller's
                    // resolution business, not syntax.
                    self.refs.push(classify(&name));
                    Ok(())
                }
                Some(Tok::LParen) => {
                    // One parenthesis is one nesting level.
                    self.enter()?;
                    let r = self.expr();
                    self.depth -= 1;
                    r?;
                    match self.bump() {
                        Some(Tok::RParen) => Ok(()),
                        _ => Err("expected ')'".into()),
                    }
                }
                _ => Err("expected a value".into()),
            }
        }

        /// The call's argument list — expressions separated by
        /// commas, empty slots included (Visio's omitted-argument
        /// commas).
        fn call_args(&mut self, name: &str) -> Result<(), String> {
            if matches!(self.peek(), Some(Tok::RParen)) {
                self.bump();
                return Ok(());
            }
            loop {
                if matches!(self.peek(), Some(Tok::Comma | Tok::RParen)) {
                    // omitted argument
                } else {
                    self.expr()?;
                }
                match self.bump() {
                    Some(Tok::Comma) => continue,
                    Some(Tok::RParen) => break,
                    _ => return Err(format!("expected ',' or ')' in {name}(...)")),
                }
            }
            Ok(())
        }
    }
    let mut w = Walk {
        toks,
        pos: 0,
        depth: 0,
        refs,
    };
    w.expr()?;
    if w.pos != toks.len() {
        return Err(format!("trailing tokens at {}", w.pos));
    }
    Ok(())
}

/// Parse a formula for syntax only — `Ok(())` when the text walks the
/// grammar cleanly, `Err(reason)` naming the first syntax failure.
/// Evaluation cannot fail here by construction: unknown functions,
/// unknown cells, and domain errors are the evaluator's fallback
/// business, never syntax.
pub fn parse_check(expr: &str) -> Result<(), String> {
    if expr.trim().is_empty() {
        // An empty formula attribute carries no formula.
        return Ok(());
    }
    let toks = tokenize(expr)?;
    let mut refs = Vec::new();
    walk(&toks, &mut refs)
}

/// [`parse_check`] with collection: the cell references the formula's
/// ident atoms carry, in source order. A syntax failure is `Err` — the
/// references of a formula that does not parse are not checkable.
pub fn cell_references(expr: &str) -> Result<Vec<CellRef>, String> {
    if expr.trim().is_empty() {
        return Ok(Vec::new());
    }
    let toks = tokenize(expr)?;
    let mut refs = Vec::new();
    walk(&toks, &mut refs)?;
    Ok(refs)
}
