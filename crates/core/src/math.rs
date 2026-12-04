//! Formulas in a text, as Markdown and the models write them: `$…$`, `$$…$$`, `\(…\)` and `\[…\]`. Where they
//! are (`at`, `formulas`), and what one inside a line of words says as words (`linear`): the window typesets a
//! formula that stands alone (`src/formula.rs`), but a line of text cannot hold a picture, so one among words is
//! drawn as the letters it would be set in where Unicode has them (`e^{-x}` as `e⁻ˣ`, `\alpha` as `α`,
//! `\frac{a}{b+c}` as `a/(b + c)`) and written out where it has none (`E_b` stays `E_b`).

use std::ops::Range;

/// A formula starting at the head of `rest`: how long its opening mark is, the byte its closing mark starts at,
/// and how long that is. `escaped` is whether a backslash stands before `rest`. `$…$` keeps to one line, opens
/// before a character that is no blank and closes after one, and not before a figure, so that two prices
/// (`$5 and $10`) are no formula; `$$…$$`, `\(…\)` and `\[…\]` may run over lines.
pub fn at(rest: &str, escaped: bool) -> Option<(usize, usize, usize)> {
    if escaped { return None }
    if let Some(after) = rest.strip_prefix("$$") {
        return after.find("$$").filter(|end| !after[..*end].trim().is_empty()).map(|end| (2, end + 2, 2));
    }
    if let Some(after) = rest.strip_prefix('$') {
        if !after.chars().next().is_some_and(|c| !c.is_whitespace() && c != '$') { return None }
        let line = after.find('\n').unwrap_or(after.len());
        let closes = |end: &usize| !after[..*end].ends_with(char::is_whitespace) && !after[..*end].ends_with('\\') && !after[end + 1..].starts_with(|c: char| c.is_ascii_digit());
        return after[..line].match_indices('$').map(|(end, _)| end).find(closes).map(|end| (1, end + 1, 1));
    }
    for (open, close) in [("\\(", "\\)"), ("\\[", "\\]")] {
        if let Some(after) = rest.strip_prefix(open) {
            return after.find(close).filter(|end| !after[..*end].trim().is_empty()).map(|end| (2, end + 2, 2));
        }
    }
    None
}

/// The formulas of a text, each whole and what is between its marks, as `at` finds them.
pub fn formulas(text: &str) -> Vec<(Range<usize>, Range<usize>)> {
    let bytes = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        let rest = &text[i..];
        match at(rest, i > 0 && bytes[i - 1] == b'\\') {
            Some((open, end, close)) => {
                out.push((i..i + end + close, i + open..i + end));
                i += end + close;
            }
            None => i += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

/// A formula as one line of words: its signs as Unicode writes them, raised and lowered parts in raised and
/// lowered characters where all of them have one, `^(…)` and `_(…)` where not, a fraction with a slash and
/// a root with √ (in brackets where they hold more than one thing), the words of `\text{…}` as written, and
/// spaces round signs that relate or join. A command it does not know stays as written.
pub fn linear(tex: &str) -> String {
    let mut reader = Reader { chars: tex.chars().collect(), at: 0, out: String::new(), tight: false, gap: false, envs: vec![] };
    reader.run(None);
    tidy(&reader.out)
}

/// The signs a formula names, as a text writes them.
const SIGNS: &[(&str, &str)] = &[
    ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ε"), ("varepsilon", "ε"), ("zeta", "ζ"), ("eta", "η"), ("theta", "θ"), ("vartheta", "ϑ"), ("iota", "ι"),
    ("kappa", "κ"), ("lambda", "λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"), ("omicron", "ο"), ("pi", "π"), ("varpi", "ϖ"), ("rho", "ρ"), ("varrho", "ϱ"), ("sigma", "σ"), ("varsigma", "ς"),
    ("tau", "τ"), ("upsilon", "υ"), ("phi", "ϕ"), ("varphi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"), ("Gamma", "Γ"), ("Delta", "Δ"), ("Theta", "Θ"), ("Lambda", "Λ"), ("Xi", "Ξ"),
    ("Pi", "Π"), ("Sigma", "Σ"), ("Upsilon", "Υ"), ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"), ("varGamma", "Γ"), ("varDelta", "Δ"),
    ("infty", "∞"), ("partial", "∂"), ("nabla", "∇"), ("ell", "ℓ"), ("hbar", "ℏ"), ("hslash", "ℏ"), ("aleph", "ℵ"), ("Re", "ℜ"), ("Im", "ℑ"), ("wp", "℘"), ("emptyset", "∅"), ("varnothing", "∅"),
    ("forall", "∀"), ("exists", "∃"), ("nexists", "∄"), ("neg", "¬"), ("lnot", "¬"), ("top", "⊤"), ("bot", "⊥"), ("angle", "∠"), ("triangle", "△"), ("square", "□"), ("Box", "□"), ("diamond", "⋄"),
    ("prime", "′"), ("degree", "°"), ("circ", "∘"), ("bullet", "•"), ("star", "⋆"), ("ast", "∗"), ("dagger", "†"), ("ddagger", "‡"), ("S", "§"), ("P", "¶"), ("checkmark", "✓"), ("dots", "…"),
    ("ldots", "…"), ("cdots", "⋯"), ("vdots", "⋮"), ("ddots", "⋱"), ("therefore", "∴"), ("because", "∵"), ("sum", "∑"), ("prod", "∏"), ("coprod", "∐"), ("int", "∫"), ("iint", "∬"),
    ("iiint", "∭"), ("oint", "∮"), ("bigcup", "⋃"), ("bigcap", "⋂"), ("bigoplus", "⨁"), ("bigotimes", "⨂"), ("langle", "⟨"), ("rangle", "⟩"), ("lvert", "|"), ("rvert", "|"), ("vert", "|"),
    ("lVert", "‖"), ("rVert", "‖"), ("Vert", "‖"), ("lfloor", "⌊"), ("rfloor", "⌋"), ("lceil", "⌈"), ("rceil", "⌉"), ("lbrace", "{"), ("rbrace", "}"), ("backslash", "\\"), ("AA", "Å"),
    ("angstrom", "Å"), ("sharp", "♯"), ("flat", "♭"), ("natural", "♮"), ("colon", ":"), ("uparrow", "↑"), ("downarrow", "↓"), ("Uparrow", "⇑"), ("Downarrow", "⇓"), ("updownarrow", "↕"),
];

/// Signs that join two things, with a space on each side: those that also stand before one thing alone (`-x`) only when something is before them.
const JOINS: &[(&str, &str)] = &[
    ("pm", "±"), ("mp", "∓"), ("times", "×"), ("cdot", "·"), ("div", "÷"), ("cup", "∪"), ("cap", "∩"), ("oplus", "⊕"), ("ominus", "⊖"), ("otimes", "⊗"), ("odot", "⊙"), ("wedge", "∧"),
    ("land", "∧"), ("vee", "∨"), ("lor", "∨"), ("setminus", "∖"), ("smallsetminus", "∖"), ("bmod", "mod"),
];

/// Signs that relate two things, with a space on each side.
const RELATIONS: &[(&str, &str)] = &[
    ("leq", "≤"), ("le", "≤"), ("geq", "≥"), ("ge", "≥"), ("leqslant", "⩽"), ("geqslant", "⩾"), ("neq", "≠"), ("ne", "≠"), ("approx", "≈"), ("sim", "∼"), ("simeq", "≃"), ("cong", "≅"),
    ("equiv", "≡"), ("propto", "∝"), ("ll", "≪"), ("gg", "≫"), ("lesssim", "≲"), ("gtrsim", "≳"), ("prec", "≺"), ("succ", "≻"), ("preceq", "⪯"), ("succeq", "⪰"), ("doteq", "≐"),
    ("asymp", "≍"), ("in", "∈"), ("notin", "∉"), ("ni", "∋"), ("subset", "⊂"), ("supset", "⊃"), ("subseteq", "⊆"), ("supseteq", "⊇"), ("subsetneq", "⊊"), ("supsetneq", "⊋"), ("mid", "∣"),
    ("nmid", "∤"), ("parallel", "∥"), ("perp", "⊥"), ("to", "→"), ("rightarrow", "→"), ("gets", "←"), ("leftarrow", "←"), ("leftrightarrow", "↔"), ("Rightarrow", "⇒"), ("Leftarrow", "⇐"),
    ("Leftrightarrow", "⇔"), ("implies", "⟹"), ("impliedby", "⟸"), ("iff", "⟺"), ("longrightarrow", "⟶"), ("longleftarrow", "⟵"), ("Longrightarrow", "⟹"), ("Longleftarrow", "⟸"),
    ("longleftrightarrow", "⟷"), ("Longleftrightarrow", "⟺"), ("mapsto", "↦"), ("longmapsto", "⟼"), ("rightleftharpoons", "⇌"), ("leftrightharpoons", "⇋"), ("xrightarrow", "→"),
    ("xleftarrow", "←"), ("nearrow", "↗"), ("searrow", "↘"), ("coloneqq", "≔"), ("vdash", "⊢"), ("models", "⊨"),
];

/// Names set upright as words, with a space before what they apply to.
const NAMES: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "coth", "log", "ln", "lg", "exp", "lim", "liminf", "limsup", "max", "min", "sup", "inf",
    "det", "arg", "deg", "dim", "gcd", "hom", "ker", "Pr", "argmax", "argmin", "tr", "Tr", "rank", "sgn", "diag", "var", "Var", "cov", "Cov", "erf",
];

/// The commands whose argument is words set in another face: the words are the same.
const FACES: &[&str] = &[
    "mathrm", "mathit", "mathbf", "mathsf", "mathtt", "boldsymbol", "bm", "pmb", "mathnormal", "textrm", "textit", "textbf", "textsf", "texttt", "textnormal", "emph", "mbox", "hbox", "text",
    "textup", "textmd", "boxed", "fbox", "displaystyle", "unicode",
];

/// The accents, as the combining marks they are drawn with.
const ACCENTS: &[(&str, char)] = &[
    ("hat", '\u{302}'), ("widehat", '\u{302}'), ("check", '\u{30C}'), ("tilde", '\u{303}'), ("widetilde", '\u{303}'), ("bar", '\u{304}'), ("overline", '\u{305}'), ("underline", '\u{332}'),
    ("vec", '\u{20D7}'), ("overrightarrow", '\u{20D7}'), ("overleftarrow", '\u{20D6}'), ("dot", '\u{307}'), ("ddot", '\u{308}'), ("breve", '\u{306}'), ("acute", '\u{301}'), ("grave", '\u{300}'),
    ("mathring", '\u{30A}'),
];

/// Commands that change nothing a line of words could show.
const SILENT: &[&str] = &[
    "left", "right", "middle", "big", "Big", "bigg", "Bigg", "bigl", "bigr", "Bigl", "Bigr", "biggl", "biggr", "Biggl", "Biggr", "bigm", "Bigm", "displaystyle", "textstyle", "scriptstyle",
    "scriptscriptstyle", "limits", "nolimits", "nonumber", "notag", "!", "strut", "mathstrut", "quad", "qquad", "allowbreak", "nobreak",
];

/// Raised characters, as `(plain, raised)`.
const RAISED: &str = "0⁰1¹2²3³4⁴5⁵6⁶7⁷8⁸9⁹+⁺-⁻−⁻=⁼(⁽)⁾a ᵃb ᵇc ᶜd ᵈe ᵉf ᶠg ᵍh ʰi ⁱj ʲk ᵏl ˡm ᵐn ⁿo ᵒp ᵖr ʳs ˢt ᵗu ᵘv ᵛw ʷx ˣy ʸz ᶻA ᴬB ᴮD ᴰE ᴱG ᴳH ᴴI ᴵJ ᴶK ᴷL ᴸM ᴹN ᴺO ᴼP ᴾR ᴿT ᵀU ᵁV ⱽW ᵂα ᵅβ ᵝγ ᵞδ ᵟθ ᶿφ ᵠχ ᵡ⊤ᵀ**∗*";

/// Lowered characters, the same.
const LOWERED: &str = "0₀1₁2₂3₃4₄5₅6₆7₇8₈9₉+₊-₋−₋=₌(₍)₎a ₐe ₑh ₕi ᵢj ⱼk ₖl ₗm ₘn ₙo ₒp ₚr ᵣs ₛt ₜu ᵤv ᵥx ₓβ ᵦγ ᵧρ ᵨφ ᵩχ ᵪ";

/// The raised or lowered form of `c` in `table`, a string of pairs (a Latin letter is followed by a space there, to keep the pairs apart in reading).
fn shifted(table: &str, c: char) -> Option<char> {
    let chars: Vec<char> = table.chars().filter(|c| *c != ' ').collect();
    chars.chunks(2).find(|pair| pair[0] == c).map(|pair| pair[1])
}

/// Letters in another alphabet: `\mathbb`, `\mathcal`, `\mathfrak`, `\mathscr`. The few that Unicode has in its
/// first plane are taken from there, the rest from the mathematical letters past it.
fn alphabet(face: &str, c: char) -> char {
    let (special, capitals, smalls): (&[(char, char)], u32, Option<u32>) = match face {
        "mathbb" | "Bbb" => (&[('C', 'ℂ'), ('H', 'ℍ'), ('N', 'ℕ'), ('P', 'ℙ'), ('Q', 'ℚ'), ('R', 'ℝ'), ('Z', 'ℤ')], 0x1D538, Some(0x1D552)),
        "mathcal" | "mathscr" => (&[('B', 'ℬ'), ('E', 'ℰ'), ('F', 'ℱ'), ('H', 'ℋ'), ('I', 'ℐ'), ('L', 'ℒ'), ('M', 'ℳ'), ('R', 'ℛ'), ('e', 'ℯ'), ('g', 'ℊ'), ('o', 'ℴ')], 0x1D49C, Some(0x1D4B6)),
        "mathfrak" => (&[('C', 'ℭ'), ('H', 'ℌ'), ('I', 'ℑ'), ('R', 'ℜ'), ('Z', 'ℨ')], 0x1D504, Some(0x1D51E)),
        _ => return c,
    };
    if let Some((_, letter)) = special.iter().find(|(plain, _)| *plain == c) { return *letter }
    let code = match c {
        'A'..='Z' => capitals + (c as u32 - 'A' as u32),
        'a'..='z' => match smalls { Some(start) => start + (c as u32 - 'a' as u32), None => return c },
        '0'..='9' if face == "mathbb" => 0x1D7D8 + (c as u32 - '0' as u32),
        _ => return c,
    };
    char::from_u32(code).unwrap_or(c)
}

/// An environment being read: its name, and what a cell and a row are parted with.
struct Env {
    name: String,
    cell: &'static str,
    row: &'static str,
}

struct Reader {
    chars: Vec<char>,
    at: usize,
    out: String,
    /// Inside a raised or lowered part: no spaces round signs.
    tight: bool,
    /// A name was just written (`sin`): a letter or figure after it is set a space apart.
    gap: bool,
    envs: Vec<Env>,
}

impl Reader {
    /// Reads to the end, or to `until` (a closing brace), which is passed over.
    fn run(&mut self, until: Option<char>) {
        while let Some(&c) = self.chars.get(self.at) {
            if Some(c) == until {
                self.at += 1;
                return;
            }
            self.at += 1;
            match c {
                '\\' => self.command(),
                '{' => self.run(Some('}')),
                '}' => {}
                '^' | '_' => {
                    let part = self.argument(true);
                    self.script(&part, c == '^');
                }
                '\'' => self.push("′"),
                '~' => self.push(" "),
                '&' => {
                    let cell = self.envs.last().map_or(" ", |env| env.cell);
                    self.push(cell);
                }
                '-' | '−' => self.join("−", false),
                '+' => self.join("+", false),
                '*' => self.join("*", false),
                '=' | '<' | '>' => self.join(&c.to_string(), true),
                c if c.is_whitespace() => {}
                c => self.push(&c.to_string()),
            }
        }
    }

    /// Writes `words`; after a name, a letter or figure a space apart.
    fn push(&mut self, words: &str) {
        if self.gap && words.starts_with(|c: char| c.is_alphanumeric()) { self.out.push(' ') }
        self.gap = false;
        self.out.push_str(words);
    }

    /// A sign between two things: a space on each side, unless it is tight, or it stands first (`-x`, `(+1)`)
    /// where it may (`relation` is false). A relation always has its spaces.
    fn join(&mut self, sign: &str, relation: bool) {
        self.gap = false;
        if self.tight { return self.out.push_str(sign) }
        let before = self.out.trim_end().chars().next_back();
        let alone = before.is_none_or(|c| "([{⟨|,;:=<>≤≥≠≈∼≡→←⇒⇔∈+−±∓×÷·".contains(c));
        if alone && !relation { return self.out.push_str(sign) }
        let trimmed = self.out.trim_end().len();
        self.out.truncate(trimmed);
        if !self.out.is_empty() { self.out.push(' ') }
        self.out.push_str(sign);
        self.out.push(' ');
    }

    /// The next argument, as words: what its braces hold, one command, or one character. `tight` reads it with no
    /// spaces round its signs, as a raised or lowered part is set.
    fn argument(&mut self, tight: bool) -> String {
        while self.chars.get(self.at).is_some_and(|c| c.is_whitespace()) { self.at += 1 }
        let Some(&c) = self.chars.get(self.at) else { return String::new() };
        let mut inner = Reader { chars: std::mem::take(&mut self.chars), at: self.at + 1, out: String::new(), tight: tight || self.tight, gap: false, envs: vec![] };
        match c {
            '{' => inner.run(Some('}')),
            '\\' => inner.command(),
            '-' => inner.out.push('−'),
            '\'' => inner.out.push('′'),
            c => inner.out.push(c),
        }
        self.at = inner.at;
        self.chars = inner.chars;
        tidy(&inner.out)
    }

    /// The next argument in braces, as written (a colour, a label, an environment's name).
    fn raw(&mut self) -> String {
        while self.chars.get(self.at).is_some_and(|c| c.is_whitespace()) { self.at += 1 }
        if self.chars.get(self.at) != Some(&'{') { return String::new() }
        let mut depth = 0;
        let start = self.at + 1;
        while let Some(&c) = self.chars.get(self.at) {
            self.at += 1;
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 { return self.chars[start..self.at - 1].iter().collect() }
                }
                _ => {}
            }
        }
        self.chars[start..].iter().collect()
    }

    /// An argument in square brackets, when one follows (`\sqrt[3]{x}`), as words.
    fn optional(&mut self) -> Option<String> {
        if self.chars.get(self.at) != Some(&'[') { return None }
        let end = (self.at..self.chars.len()).find(|i| self.chars[*i] == ']')?;
        let inner: String = self.chars[self.at + 1..end].iter().collect();
        self.at = end + 1;
        Some(linear(&inner))
    }

    /// A part raised (`sup`) or lowered: in raised or lowered characters when all of it has them, else marked.
    /// It hangs on what is before it, so a name before it keeps its space for what comes after (`\log_2 x`).
    fn script(&mut self, part: &str, sup: bool) {
        if part.is_empty() { return }
        let gap = std::mem::take(&mut self.gap);
        let table = if sup { RAISED } else { LOWERED };
        let shifted: Option<String> = part.chars().filter(|c| !c.is_whitespace()).map(|c| shifted(table, c)).collect();
        match shifted {
            // A prime raised is a prime, a ring raised is a degree.
            _ if sup && part.chars().all(|c| c == '′') => self.out.push_str(part),
            _ if sup && part == "∘" => self.out.push('°'),
            Some(shifted) if !shifted.is_empty() => self.out.push_str(&shifted),
            _ => {
                let mark = if sup { "^" } else { "_" };
                if part.chars().count() == 1 { self.out.push_str(&format!("{mark}{part}")) } else { self.out.push_str(&format!("{mark}({part})")) }
            }
        }
        self.gap = gap;
    }

    fn command(&mut self) {
        let Some(&first) = self.chars.get(self.at) else { return self.push("\\") };
        if !first.is_ascii_alphabetic() {
            self.at += 1;
            return match first {
                ',' | ':' | ';' | '>' | ' ' => self.push(" "),
                '!' => {}
                '\\' => {
                    let row = self.envs.last().map_or("; ", |env| env.row);
                    self.push(row);
                }
                '|' => self.push("‖"),
                '{' | '}' | '_' | '%' | '&' | '#' | '$' => self.push(&first.to_string()),
                other => self.push(&format!("\\{other}")),
            };
        }
        let end = (self.at..self.chars.len()).find(|i| !self.chars[*i].is_ascii_alphabetic()).unwrap_or(self.chars.len());
        let name: String = self.chars[self.at..end].iter().collect();
        self.at = end;
        let name = name.as_str();
        if let Some((_, sign)) = SIGNS.iter().find(|(known, _)| *known == name) { return self.push(sign) }
        if let Some((_, sign)) = JOINS.iter().find(|(known, _)| *known == name) {
            if name == "bmod" { return self.join("mod", true) }
            return self.join(sign, false);
        }
        if let Some((_, sign)) = RELATIONS.iter().find(|(known, _)| *known == name) {
            // An arrow with words over it: the arrow.
            if name.starts_with('x') {
                let _ = self.optional();
                let _ = self.raw();
            }
            return self.join(sign, true);
        }
        if NAMES.contains(&name) {
            if self.out.ends_with(|c: char| c.is_alphanumeric()) { self.out.push(' ') }
            self.push(name);
            self.gap = true;
            return;
        }
        if let Some((_, mark)) = ACCENTS.iter().find(|(known, _)| *known == name) {
            let part = self.argument(false);
            // A line over or under several letters is over or under each; another accent sits on the last.
            let marked: String = if matches!(name, "overline" | "underline") {
                part.chars().flat_map(|c| if c.is_whitespace() { vec![c] } else { vec![c, *mark] }).collect()
            } else {
                format!("{part}{mark}")
            };
            return self.push(&marked);
        }
        match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let (over, under) = (self.argument(false), self.argument(false));
                self.push(&format!("{}/{}", bracketed(&over), bracketed(&under)));
            }
            "binom" | "dbinom" | "tbinom" => {
                let (n, k) = (self.argument(false), self.argument(false));
                self.push(&format!("C({n}, {k})"));
            }
            "sqrt" => {
                let degree = self.optional();
                let part = self.argument(false);
                if let Some(degree) = degree {
                    let raised: Option<String> = degree.chars().map(|c| shifted(RAISED, c)).collect();
                    self.push(&raised.unwrap_or(degree));
                }
                let root = if part.chars().count() > 1 { format!("√({part})") } else { format!("√{part}") };
                self.push(&root);
            }
            "operatorname" | "mathop" => {
                let words = self.argument(false);
                self.push(words.trim_end_matches('*'));
                self.gap = true;
            }
            "text" | "textrm" | "textit" | "textbf" | "textsf" | "texttt" | "textnormal" | "textup" | "textmd" | "emph" | "mbox" | "hbox" => {
                // The words as they are written, their spaces kept.
                let words = self.raw();
                self.push(&words);
            }
            face if FACES.contains(&face) => {
                let part = self.argument(false);
                self.push(&part);
            }
            "mathbb" | "Bbb" | "mathcal" | "mathscr" | "mathfrak" => {
                let part = self.argument(false);
                let letters: String = part.chars().map(|c| alphabet(name, c)).collect();
                self.push(&letters);
            }
            "overset" | "stackrel" | "underset" => {
                let (over, base) = (self.argument(false), self.argument(false));
                self.push(&base);
                self.script(&over, name != "underset");
            }
            "overbrace" | "underbrace" => {
                let part = self.argument(false);
                self.push(&part);
            }
            "color" => {
                let _ = self.raw();
            }
            "textcolor" | "colorbox" => {
                let _ = self.raw();
                let part = self.argument(false);
                self.push(&part);
            }
            "label" | "hspace" | "vspace" | "phantom" | "hphantom" | "vphantom" => {
                let _ = self.raw();
            }
            "tag" => {
                let label = self.raw();
                self.push(&format!("  ({label})"));
            }
            "pmod" => {
                let part = self.argument(false);
                self.push(&format!(" (mod {part})"));
            }
            "mod" => self.join("mod", true),
            "not" => {
                let next = self.argument(false);
                let negated = match next.as_str() {
                    "=" => "≠".to_string(),
                    "∈" => "∉".to_string(),
                    "⊂" => "⊄".to_string(),
                    other => format!("{other}\u{338}"),
                };
                self.join(&negated, true);
            }
            "begin" => {
                let env = self.raw();
                if env.starts_with("array") || env == "matrix*" || env.ends_with("matrix*") { let _ = self.optional(); let _ = self.raw(); }
                let base = env.trim_end_matches('*');
                let (open, cell, row) = match base {
                    "pmatrix" => ("(", ", ", "; "),
                    "bmatrix" => ("[", ", ", "; "),
                    "Bmatrix" => ("{", ", ", "; "),
                    "vmatrix" => ("|", ", ", "; "),
                    "Vmatrix" => ("‖", ", ", "; "),
                    "matrix" | "smallmatrix" | "array" => ("", ", ", "; "),
                    "cases" | "dcases" => ("{", ", ", "; "),
                    _ => ("", "", "; "),
                };
                self.push(open);
                self.envs.push(Env { name: env.clone(), cell, row });
            }
            "end" => {
                let env = self.raw();
                if self.envs.last().is_some_and(|open| open.name == env) { self.envs.pop(); }
                let close = match env.trim_end_matches('*') {
                    "pmatrix" => ")",
                    "bmatrix" => "]",
                    "Bmatrix" => "}",
                    "vmatrix" => "|",
                    "Vmatrix" => "‖",
                    _ => "",
                };
                // A row that ends the environment parts nothing.
                let ended = self.out.trim_end_matches([' ', ';']).len();
                self.out.truncate(ended);
                self.push(close);
            }
            silent if SILENT.contains(&silent) => {
                if matches!(silent, "quad" | "qquad") { self.push(" ") }
                // `\left.` and `\right.` are no bracket.
                if matches!(silent, "left" | "right" | "middle") && self.chars.get(self.at) == Some(&'.') { self.at += 1 }
            }
            // Not known: as written, with what its braces hold.
            other if self.chars.get(self.at) == Some(&'{') => {
                let part = self.argument(false);
                self.push(&format!("\\{other}{{{part}}}"));
            }
            other => self.push(&format!("\\{other}")),
        }
    }
}

/// A part of a fraction as it stands by a slash: in brackets when it holds more than one thing.
fn bracketed(part: &str) -> String {
    let part = part.trim();
    let whole = |open: char, close: char| part.starts_with(open) && part.ends_with(close) && part[open.len_utf8()..part.len() - close.len_utf8()].chars().all(|c| c != open && c != close);
    let one = !part.contains(|c: char| c.is_whitespace() || "+−-=<>±∓×÷·/,".contains(c));
    if one || whole('(', ')') { part.to_string() } else { format!("({part})") }
}

/// Runs of spaces as one, none at the ends.
fn tidy(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    for c in words.trim().chars() {
        if c == ' ' && out.ends_with(' ') { continue }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_are_found_by_their_marks() {
        let found = |text: &str| formulas(text).into_iter().map(|(_, inner)| text[inner].to_string()).collect::<Vec<_>>();
        assert_eq!(found("where $x^2$ and $$\\frac{a}{b}$$ and \\(y\\) and \\[z\\]"), ["x^2", "\\frac{a}{b}", "y", "z"]);
        // Two prices are no formula, nor a dollar before a blank, nor one escaped.
        assert!(found("between $5 and $10 a day").is_empty());
        assert!(found("it costs $ 5, or $").is_empty());
        assert!(found("a \\$x$ written").is_empty());
        // `$…$` keeps to one line.
        assert!(found("$a\nb$").is_empty());
        assert_eq!(found("$$\na = b\n$$"), ["\na = b\n"]);
        // Empty marks hold nothing.
        assert!(found("$$ $$").is_empty());
    }

    #[test]
    fn a_formula_among_words_is_written_as_words() {
        assert_eq!(linear(r"\Delta G = -RT\ln K"), "ΔG = −RT ln K");
        assert_eq!(linear(r"10^{-3}"), "10⁻³");
        assert_eq!(linear(r"x_i^2 + y_{ij}"), "xᵢ² + yᵢⱼ");
        assert_eq!(linear(r"\text{CO}_2"), "CO₂");
        assert_eq!(linear(r"|\log_2 \mathrm{FC}| > 1"), "|log₂ FC| > 1");
        assert_eq!(linear(r"p < 0.05"), "p < 0.05");
        assert_eq!(linear(r"\alpha\beta \leq \sqrt{\alpha\beta}"), "αβ ≤ √(αβ)");
        assert_eq!(linear(r"\sqrt{2}"), "√2");
        assert_eq!(linear(r"\sqrt[3]{x+1}"), "³√(x + 1)");
        assert_eq!(linear(r"\hat{\beta} = (X^\top X)^{-1} X^\top y"), "β̂ = (XᵀX)⁻¹Xᵀy");
        assert_eq!(linear(r"X^T"), "Xᵀ");
        assert_eq!(linear(r"\mathbb{R}^n"), "ℝⁿ");
        assert_eq!(linear(r"\mathcal{L}"), "ℒ");
        assert_eq!(linear(r"f'(x)"), "f′(x)");
        assert_eq!(linear(r"37^\circ\text{C}"), "37°C");
        assert_eq!(linear(r"x^*"), "x*");
    }

    #[test]
    fn raised_parts_without_raised_letters_are_written_out() {
        // The formula of issue 537: there is no lowered `b` or `f`, so the exponent is written out.
        assert_eq!(linear(r"e^{-(E_f+E_b)}"), "e^(−(E_f+E_b))");
        assert_eq!(linear(r"e^{E_b}"), "e^(E_b)");
        assert_eq!(linear(r"x^q"), "x^q");
        assert_eq!(linear(r"K_m"), "Kₘ");
        assert_eq!(linear(r"V_{\max}"), "Vₘₐₓ");
    }

    #[test]
    fn a_fraction_is_written_with_a_slash() {
        assert_eq!(linear(r"\frac{1}{2}"), "1/2");
        assert_eq!(linear(r"v = \frac{V_{max}[S]}{K_m + [S]}"), "v = Vₘₐₓ[S]/(Kₘ + [S])");
        assert_eq!(linear(r"p = \frac{1}{1 + e^{E_b}\left(1 + e^{E_f}\right)}"), "p = 1/(1 + e^(E_b)(1 + e^(E_f)))");
        assert_eq!(linear(r"\frac{(a+b)}{c}"), "(a + b)/c");
        assert_eq!(linear(r"\binom{n}{k}"), "C(n, k)");
    }

    #[test]
    fn signs_are_spaced_as_they_join() {
        assert_eq!(linear(r"a+b=c"), "a + b = c");
        assert_eq!(linear(r"-x"), "−x");
        assert_eq!(linear(r"f(-x) = -f(x)"), "f(−x) = −f(x)");
        assert_eq!(linear(r"a \pm b \times c"), "a ± b × c");
        assert_eq!(linear(r"a*b"), "a * b");
        assert_eq!(linear(r"x \in A \cup B"), "x ∈ A ∪ B");
        assert_eq!(linear(r"a \not= b"), "a ≠ b");
        assert_eq!(linear(r"\sin x + \cos(x)"), "sin x + cos(x)");
        assert_eq!(linear(r"\operatorname{tr}A"), "tr A");
        assert_eq!(linear(r"\sum_{i=1}^{n} x_i"), "∑ᵢ₌₁ⁿxᵢ");
    }

    #[test]
    fn what_has_no_letters_of_its_own_is_left_readable() {
        assert_eq!(linear(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}"), "(a, b; c, d)");
        assert_eq!(linear(r"\text{if } x > 0"), "if x > 0");
        assert_eq!(linear(r"\textcolor{red}{x}"), "x");
        assert_eq!(linear(r"\foo{x}"), "\\foo{x}");
        assert_eq!(linear(r"a \quad b"), "a b");
        assert_eq!(linear(r"\left. x \right|"), "x|");
        // Half a formula, as an answer still being written has it, does not panic.
        for half in [r"\frac{1}{", r"x^", r"\sqrt[3", r"\begin{cases", r"\", r"{"] { let _ = linear(half); }
    }
}
