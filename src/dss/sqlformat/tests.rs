//! sqlformat_test.go, ported: « Format » changes case, blanks, the place of a
//! comma and indentation, and never a token.

use super::*;

fn opts(keywords: KeywordCase, off: &[&str]) -> FormatOptions {
    FormatOptions { keywords, off: off.iter().map(|s| s.to_string()).collect() }
}

/// Formats `got` again with the same options: nothing may move.
fn assert_stable(got: &str, o: &FormatOptions) {
    let (again, n) = format_sql(got, o);
    assert!(again == got && n == 0, "le formatage n'est pas stable ({n} changements) :\n{again}");
}

/// The formatter changes the case of SQL's words and the blanks at line ends,
/// and nothing inside a string, a quoted name, a comment or a variable.
#[test]
fn format_sql_touches_only_words_and_blanks() {
    let input = "select \"Select\", count(*) as n, 'from x'  \t\n\
                 from ${projectKey}_t -- select from  \n\
                 \twhere date = 'a''b' and first_value(x) over () is not null\n\n\n";
    let upper = opts(KeywordCase::Upper, &[]);
    let (got, n) = format_sql(input, &upper);
    let want = "SELECT \"Select\", COUNT(*) AS n, 'from x'\n\
                FROM ${projectKey}_t -- select from\n    \
                WHERE date = 'a''b' AND FIRST_VALUE(x) OVER () IS NOT NULL\n";
    assert_eq!(got, want);
    assert!(n > 0, "aucun changement compté");
    assert_stable(&got, &upper);
    let (lower, _) = format_sql(&got, &opts(KeywordCase::Lower, &[]));
    assert!(lower.starts_with("select \"Select\", count(*) as n"), "minuscules : {lower:?}");
}

/// Joined back, the tokens are the text, whatever it holds.
#[test]
fn lex_sql_is_lossless() {
    for s in ["", "'unterminated", "/* open", "${x", r#""a""b" -- c"#, "é ü\n\t", "$$ open", "a $$ x $$ b"] {
        assert_eq!(lex_sql(s).iter().map(|t| t.text.as_str()).collect::<String>(), s);
    }
}

/// Unquoted names are lower-cased, and what only looks like one is not: a key
/// in a path into semi-structured data, a stage path, a quoted name, the text
/// of a string, a variable, a type's own spelling.
#[test]
fn format_sql_lowers_names_but_not_what_is_not_a_name() {
    let input = "select A.Id, \"Mixed\", payload:Items.Code::VARCHAR as Code, `Tick`, 'Str'\n\
                 from ${Prj}_Orders O where x = @Stage/Dir/File.csv and Y = :Bind\n";
    let (got, _) = format_sql(input, &opts(KeywordCase::Upper, &["wrap-args", "leading-commas"]));
    let want = "SELECT a.id, \"Mixed\", payload:Items.Code::VARCHAR AS code, `Tick`, 'Str'\n\
                FROM ${Prj}_orders o WHERE x = @Stage/Dir/File.csv AND y = :Bind\n";
    assert_eq!(got, want);
    let (kept, _) = format_sql(input, &opts(KeywordCase::Keep, &["lowercase-names", "wrap-args", "leading-commas"]));
    assert_eq!(kept, input, "noms laissés tels quels");
}

/// A call with two arguments or more has one per line, its closing parenthesis
/// on a line of its own; the commas lead their lines; what is not a call (IN,
/// OVER, the size of a type, the columns of a CTE) is left alone.
#[test]
fn format_sql_wraps_calls_and_leads_with_commas() {
    let input = "with c(a, b) as (select 1, 2)\n\
                 select coalesce(nullif(x, ''), 'n/a') as n, cast(z as number(38, 0)) as z,\n  \
                 sum(a) over (partition by p, q) as s\n\
                 from c where k in (1, 2)\n";
    let want = "with c(a, b) as (select 1, 2)\n\
                select coalesce(\n    nullif(\n        x\n        , ''\n    )\n    , 'n/a'\n\
                ) as n, cast(z as number(38, 0)) as z\n\
                , sum(a) over (partition by p, q) as s\n\
                from c where k in (1, 2)\n";
    let o = opts(KeywordCase::Lower, &[]);
    let (got, n) = format_sql(input, &o);
    assert_eq!(got, want);
    assert!(n > 0, "aucun changement compté");
    assert_stable(&got, &o);
    let (trailing, _) = format_sql(input, &opts(KeywordCase::Lower, &["leading-commas"]));
    assert!(trailing.contains("        x,\n        ''\n    ),\n    'n/a'\n)"), "virgules en fin de ligne :\n{trailing}");
    let (flat, _) = format_sql(input, &opts(KeywordCase::Lower, &["wrap-args", "leading-commas"]));
    assert_eq!(flat, input, "sans les étapes de mise en page");
}

/// A comment stays on its line when a comma moves, and a line comment never
/// swallows a comma.
#[test]
fn format_sql_keeps_comments_where_they_are() {
    let input = "select a,\n  -- why\n  b, -- tail\n  f(x -- cx\n  , y)\nfrom t\n";
    let want = "select a\n  -- why\n, b -- tail\n, f(\n    x -- cx\n    , y\n)\nfrom t\n";
    let o = opts(KeywordCase::Lower, &[]);
    let (got, _) = format_sql(input, &o);
    assert_eq!(got, want);
    assert_stable(&got, &o);
}

/// Whatever the steps do, the query's tokens are the same, in the same order:
/// only case, blanks and the place of a comma differ.
#[test]
fn format_sql_never_changes_the_tokens() {
    let corpus = [
        "SELECT A, B, COALESCE(C, D) FROM T WHERE X IN (1, 2) AND Y = 'a,b' -- c, d\n",
        "select\n  a,\n  b,\n  /* x,\n y */ c,\n  case when a then 1 else 2 end as k, f(\n  g(1, 2), 3) z\nfrom t,\n u\n",
        "with c(a, b) as (select 1 as a, 2 as b), d as (select * from c) select * from d\n",
        "select $1:Key.Sub[0]::int, iff(a, b, c), date_trunc('day', ts) from @st/Dir/f.csv (file_format => 'F')\n",
        "insert into t(a, b) values (1, 2), (3, 4);\nselect sum(x) over (partition by p, q order by r rows between unbounded preceding and current row) from t\n",
        "select a,\nfrom t\n",
        "select f(a,\n)\n",
        "select f(,)\n",
    ];
    // A comma moved across a comment is the same token order once the comments
    // are set aside.
    let canon = |s: &str| {
        lex_sql(s).iter().filter(|t| !is_blank(t) && t.kind != TokKind::Comment).map(|t| t.text.to_lowercase()).collect::<Vec<_>>().join(" ")
    };
    for kw in [KeywordCase::Upper, KeywordCase::Lower, KeywordCase::Keep] {
        let o = opts(kw, &[]);
        for input in corpus {
            let (out, _) = format_sql(input, &o);
            assert_eq!(canon(&out), canon(input), "{input:?} devient {out:?}");
            assert_stable(&out, &o);
        }
    }
}

/// What a parenthesis opens at the end of a line sits one step in from that
/// line, as a block, and its closing parenthesis comes back to it; the lines
/// outside any parenthesis, and the indentation inside a block, stay as written.
#[test]
fn format_sql_indents_what_parentheses_hold() {
    let input = concat!(
        "with a as (\n",
        "select x\n",
        "  from t -- (\n",
        "        where y = '('\n",
        "           )\n",
        "select *\n",
        "  from (\n",
        "            select z\n",
        "            from u\n",
        "                where exists (\n",
        "            select 1\n",
        "        )\n",
        "     ) b\n",
    );
    let want = concat!(
        "with a as (\n",
        "    select x\n",
        "      from t -- (\n",
        "            where y = '('\n",
        ")\n",
        "select *\n",
        "  from (\n",
        "      select z\n",
        "      from u\n",
        "          where exists (\n",
        "              select 1\n",
        "          )\n",
        "  ) b\n",
    );
    let mut o = opts(KeywordCase::Keep, &["lowercase-names", "wrap-args", "leading-commas"]);
    let (got, n) = format_sql(input, &o);
    assert_eq!(got, want);
    assert!(n > 0, "aucun changement compté");
    assert_stable(&got, &o);
    o.off.insert("indent".into());
    assert_eq!(format_sql(input, &o).0, input, "indentation coupée, et pourtant");
}

/// Arguments lined up under a parenthesis opened mid-line move with their line,
/// and only with it.
#[test]
fn format_sql_indent_keeps_aligned_arguments() {
    let input = "select (\n  coalesce(a,\n           b)\n)\n";
    let want = "select (\n    coalesce(a,\n             b)\n)\n";
    assert_eq!(format_sql(input, &opts(KeywordCase::Keep, &["wrap-args", "leading-commas"])).0, want);
}

/// Under a leading comma, what a parenthesis opens is indented from the comma,
/// and the closing parenthesis comes back under it, where its line starts.
#[test]
fn format_sql_indents_from_the_leading_comma() {
    let input = "select a\n    , coalesce(\n            b\n          , c\n            )\n    , (\n  select 1\n      )\nfrom t\n";
    let want = "select a\n    , coalesce(\n        b\n        , c\n    )\n    , (\n        select 1\n    )\nfrom t\n";
    let o = opts(KeywordCase::Keep, &["lowercase-names"]);
    let (got, _) = format_sql(input, &o);
    assert_eq!(got, want);
    assert_stable(&got, &o);
}
