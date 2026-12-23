//! Which lines of a source file define something (`fs.outline`, section 6):
//! functions, types, classes, headings. It goes by patterns for each
//! language, one line at a time, and not by a parser: quick, the same for a
//! broken file, and now and then wrong about unusual code, which the tool's
//! help says.

use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

/// Words that look like the name of a function before a bracket and are not.
const NOT_NAMES: [&str; 18] = [
    "if", "for", "while", "switch", "catch", "return", "else", "do", "try", "with", "match",
    "function", "new", "throw", "await", "sizeof", "using", "lock",
];

/// One language: the endings of its files and its patterns. In each the
/// group `n` is the name; a pattern without it names nothing by itself.
struct Language {
    endings: &'static [&'static str],
    patterns: &'static [&'static str],
}

const LANGUAGES: [Language; 13] = [
    Language {
        endings: &["rs"],
        patterns: &[
            r#"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:(?:default|const|async|unsafe|extern(?:\s+"[^"]*")?)\s+)*(?:fn|struct|enum|trait|union|mod|type|static(?:\s+mut)?|const)\s+(?P<n>[A-Za-z_]\w*)"#,
            r"^\s*macro_rules!\s*(?P<n>\w+)",
            r"^\s*(?:unsafe\s+)?impl\b",
        ],
    },
    Language {
        endings: &[
            "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "svelte", "vue", "html", "htm",
        ],
        patterns: &[
            r"^\s*(?:export\s+)?(?:default\s+)?(?:declare\s+)?(?:abstract\s+)?(?:async\s+)?(?:function\s*\*?|class|interface|enum|namespace)\s+(?P<n>[\w$]+)",
            r"^\s*(?:export\s+)?(?:declare\s+)?type\s+(?P<n>[\w$]+)[^=]*=",
            r"^\s*(?:export\s+)?(?:const|let|var)\s+(?P<n>[\w$]+)\s*(?::.+?)?=\s*(?:async\s*)?(?:function\b|[\w$]+\s*=>|\(.*=>|\(\s*$|<[^>]*>\()",
            r"^export\s+(?:const|let|var)\s+(?P<n>[\w$]+)",
            r"^\s+(?:(?:public|private|protected|static|readonly|async|override|get|set)\s+)*\*?(?P<n>#?[\w$]+)\s*(?:<[^>]*>)?\(.*\{\s*$",
        ],
    },
    Language {
        endings: &["py", "pyi"],
        patterns: &[r"^\s*(?:async\s+)?(?:def|class)\s+(?P<n>\w+)"],
    },
    Language {
        endings: &["go"],
        patterns: &[
            r"^func\s+(?:\([^)]*\)\s*)?(?P<n>\w+)",
            r"^(?:type|const|var)\s+(?P<n>\w+)",
        ],
    },
    Language {
        endings: &[
            "java", "cs", "kt", "kts", "swift", "scala", "dart", "groovy",
        ],
        patterns: &[
            r"^\s*(?:@\w+\s+)*(?:(?:public|private|protected|internal|fileprivate|open|static|final|abstract|sealed|partial|data|override|suspend|inline|readonly|mutating|implicit|case)\s+)*(?:class|interface|enum|record|struct|object|protocol|extension|actor|namespace|trait|mixin|fun|func|def)\s+(?:<[^>]*>\s*)?(?P<n>[\w.]+)",
            r"^\s+(?:(?:public|private|protected|internal|static|final|abstract|override|virtual|async|sealed|synchronized|extern|unsafe|partial)\s+)+(?:[\w<>\[\],.?]+\s+)*(?P<n>\w+)\s*(?:<[^>]*>)?\(",
        ],
    },
    Language {
        endings: &[
            "c", "h", "cc", "cpp", "cxx", "hh", "hpp", "hxx", "ino", "m", "mm",
        ],
        patterns: &[
            r"^\s*(?:typedef\s+)?(?:template\s*<.*>\s*)?(?:struct|class|enum(?:\s+class)?|union|namespace)\s+(?P<n>\w+)[^;()]*$",
            r"^\s*#\s*define\s+(?P<n>\w+)",
            r"^[A-Za-z_][\w:<>,*&\s]*?[\s*&](?P<n>~?[A-Za-z_][\w:~]*)\s*\([^;]*$",
        ],
    },
    Language {
        endings: &["rb", "rake"],
        patterns: &[r"^\s*(?:def|class|module)\s+(?P<n>[\w.:]+[?!=]?)"],
    },
    Language {
        endings: &["php"],
        patterns: &[
            r"^\s*(?:(?:public|private|protected|static|abstract|final|readonly)\s+)*(?:function|class|interface|trait|enum)\s+&?(?P<n>\w+)",
        ],
    },
    Language {
        endings: &["lua", "luau"],
        patterns: &[
            r"^\s*(?:local\s+)?function\s+(?P<n>[\w.:]+)",
            r"^\s*(?:local\s+)?(?P<n>[\w.]+)\s*=\s*function\b",
            r"^\s*(?:export\s+)?type\s+(?P<n>\w+)[^=]*=",
        ],
    },
    Language {
        endings: &["sh", "bash", "zsh"],
        patterns: &[
            r"^\s*function\s+(?P<n>[\w:.-]+)",
            r"^\s*(?P<n>[\w:.-]+)\s*\(\)",
        ],
    },
    Language {
        endings: &["ps1", "psm1"],
        patterns: &[r"^\s*(?i:function|filter|class|enum)\s+(?P<n>[\w:-]+)"],
    },
    Language {
        endings: &["sql"],
        patterns: &[
            r#"^\s*(?i:create\s+(?:or\s+replace\s+)?(?:temp(?:orary)?\s+|unique\s+|materialized\s+)*(?:table|view|function|procedure|index|trigger|type|schema)\s+(?:if\s+not\s+exists\s+)?)(?P<n>[\w."`\[\]]+)"#,
        ],
    },
    Language {
        endings: &["md", "markdown"],
        patterns: &[r"^#{1,6}\s+(?P<n>\S.*?)\s*#*\s*$"],
    },
];

/// Lines longer than this, in bytes, define nothing here: they are data or
/// made by a tool, and every pattern would go through all of them.
const MAX_LINE: usize = 2_000;

/// The patterns of a file's language.
#[derive(Clone, Copy)]
pub(crate) struct Definitions(&'static [Regex]);

/// The patterns for `path` by its ending; `None` for a kind of file this
/// tool does not know.
pub(crate) fn for_file(path: &Path) -> Option<Definitions> {
    static BUILT: OnceLock<Vec<Vec<Regex>>> = OnceLock::new();
    let ending = path.extension()?.to_str()?.to_ascii_lowercase();
    let at = LANGUAGES
        .iter()
        .position(|l| l.endings.contains(&ending.as_str()))?;
    let built = BUILT.get_or_init(|| {
        LANGUAGES
            .iter()
            .map(|l| {
                l.patterns
                    .iter()
                    .filter_map(|p| Regex::new(p).ok())
                    .collect()
            })
            .collect()
    });
    built.get(at).map(|v| Definitions(v))
}

impl Definitions {
    /// Whether `line` defines something; with `name`, whether it defines
    /// that. The last part of a longer name counts too (`read` for
    /// `File::read`), and a line that names nothing by itself (an `impl`)
    /// counts when the word is in it.
    pub(crate) fn in_line(self, line: &str, name: Option<&str>) -> bool {
        if line.len() > MAX_LINE {
            return false;
        }
        self.0.iter().any(|re| {
            let Some(c) = re.captures(line) else {
                return false;
            };
            let Some(n) = c.name("n").map(|m| m.as_str()) else {
                return name.is_none_or(|want| {
                    line.split(|c: char| !c.is_alphanumeric() && c != '_')
                        .any(|w| w == want)
                });
            };
            if NOT_NAMES.contains(&n) {
                return false;
            }
            name.is_none_or(|want| {
                n == want
                    || n.rsplit(['.', ':', '#'])
                        .next()
                        .is_some_and(|last| last == want)
            })
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_is_valid() {
        for l in &LANGUAGES {
            for p in l.patterns {
                Regex::new(p).unwrap();
            }
        }
    }

    /// The lines of `text` that define something in a file called `file`.
    fn found<'a>(file: &str, text: &'a str) -> Vec<&'a str> {
        let d = for_file(Path::new(file)).unwrap();
        text.lines()
            .filter(|l| d.in_line(l, None))
            .map(str::trim)
            .collect()
    }

    #[test]
    fn definitions_are_found_and_calls_are_not() {
        assert_eq!(
            found(
                "a.rs",
                "use x;\npub(crate) async fn run(a: u8) {\n    let fnord = 1;\n    call(fnord);\n}\nconst MAX: u8 = 1;\nimpl Foo for Bar {\n    const fn one() {}\nstruct S;\n// fn no\nmacro_rules! m {"
            ),
            [
                "pub(crate) async fn run(a: u8) {",
                "const MAX: u8 = 1;",
                "impl Foo for Bar {",
                "const fn one() {}",
                "struct S;",
                "macro_rules! m {"
            ]
        );
        assert_eq!(
            found(
                "a.TSX",
                "import x from 'x';\nexport default class A extends B {\n  private async go(a: string): Promise<void> {\n    if (a) {\n    for (const x of y) {\n    foo(bar);\n  }\nexport const f = (a: number) => a;\nconst n = 3;\nexport type T = string;\nfunction* gen() {"
            ),
            [
                "export default class A extends B {",
                "private async go(a: string): Promise<void> {",
                "export const f = (a: number) => a;",
                "export type T = string;",
                "function* gen() {"
            ]
        );
        assert_eq!(
            found(
                "a.html",
                "<!DOCTYPE html>\n<body class=\"a\">\n<p>The function of a class is a type = x.</p>\n<script>\n    function draw(a) {\n    draw(1);\n    const go = () => {\n    class Bird {\n    if (a) {\n</script>"
            ),
            ["function draw(a) {", "const go = () => {", "class Bird {"]
        );
        assert_eq!(
            found(
                "a.py",
                "import os\nclass A(B):\n    async def go(self):\n        return define(x)\n"
            ),
            ["class A(B):", "async def go(self):"]
        );
        assert_eq!(
            found(
                "a.cs",
                "using X;\nnamespace N {\n  public sealed class A {\n    public static async Task<int> Go(int a) {\n      Console.Write(a);\n      return Go(a);"
            ),
            [
                "namespace N {",
                "public sealed class A {",
                "public static async Task<int> Go(int a) {"
            ]
        );
        assert_eq!(
            found(
                "a.cpp",
                "#include <x>\n#define MAX 3\nclass A : B {\nint A::go(int a) {\n  go(a);\nint later(int);\nreturn (1);"
            ),
            ["#define MAX 3", "class A : B {", "int A::go(int a) {"]
        );
        assert_eq!(
            found("a.md", "# One\ntext\n### Two ##\n#no"),
            ["# One", "### Two ##"]
        );
    }

    #[test]
    fn a_name_is_matched_whole_or_by_its_last_part() {
        let d = for_file(Path::new("a.cpp")).unwrap();
        assert!(d.in_line("int A::go(int a) {", Some("go")));
        assert!(d.in_line("int A::go(int a) {", Some("A::go")));
        assert!(!d.in_line("int A::going(int a) {", Some("go")));
        let d = for_file(Path::new("a.rs")).unwrap();
        assert!(d.in_line("impl Foo for Bar {", Some("Bar")));
        assert!(!d.in_line("impl Foo for Bar {", Some("Ba")));
        assert!(!d.in_line(&format!("fn x() {{}} // {}", "é".repeat(MAX_LINE)), None));
        assert!(for_file(Path::new("a.bin")).is_none());
        assert!(for_file(Path::new("Makefile")).is_none());
    }
}

#[cfg(test)]
mod last_tests {
    use super::*;

    /// A name ending in half of a pair of UTF-16 units is no text.
    #[cfg(windows)]
    #[test]
    fn a_file_whose_ending_is_no_text_is_of_no_known_kind() {
        use std::os::windows::ffi::OsStringExt;
        let name = std::ffi::OsString::from_wide(&[u16::from(b'a'), u16::from(b'.'), 0xD800]);
        assert!(for_file(Path::new(&name)).is_none());
    }
}
