//! Standalone, script-free migration report.
use bellcheck_core::ScanReport;
use std::fmt::Write as _;

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Render a complete document without external resources.
pub fn render(report: &ScanReport) -> String {
    let mut out = String::from(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'">
<title>Bellcheck | Migration report</title><style>
*{box-sizing:border-box}
body{background:#f4f6f8;color:#14243c;font:16px/1.55 system-ui,sans-serif;margin:0}
main{margin:auto;max-width:960px;padding:clamp(16px,5vw,52px);overflow-wrap:anywhere}
header{border-top:5px solid #087364;padding-top:18px}
h1,h2,h3,p{margin:.55em 0}h1{font-size:clamp(26px,5vw,40px);letter-spacing:-.04em}
small,code,footer{color:#495b71}a{color:#00695e}
section{display:grid;grid-template-columns:repeat(auto-fit,minmax(125px,1fr));gap:10px;margin:26px 0}
section div,article{background:white;border:1px solid #d9e1e8;padding:16px;border-radius:9px}
section strong{display:block;font-size:28px}article{margin:14px 0;border-left:4px solid #32639b}
.error{border-left-color:#b7263e}.warn,.warning{border-left-color:#a85b06}
article b{color:#094e54}footer{margin-top:30px;border-top:1px solid #ccd6df}
@media print{body{background:white}article{break-inside:avoid}main{padding:0}}
</style></head><body><main><header>"#,
    );
    let _ = writeln!(out, "<b>Bellcheck {}</b> · <small>{}</small><h1>Migration report</h1><code>{}</code></header><section>",
        escape(&report.tool.version), escape(&report.started_at), escape(&report.target.value));
    let counts = &report.summary.findings_by_severity;
    for (label, value) in [
        ("Findings", report.summary.findings_total),
        ("Errors", counts.error),
        ("Warnings", counts.warn),
        ("Info", counts.info),
    ] {
        let _ = writeln!(out, "<div>{label}<strong>{value}</strong></div>");
    }
    out.push_str("</section><h2>Findings</h2>");
    if report.findings.is_empty() {
        out.push_str("<p>No findings. Review the limits below for coverage.</p>");
    }
    for f in &report.findings {
        let _ = writeln!(
            out,
            "<article class=\"{}\"><b>{} · {}</b> · {} confidence<h3>{}</h3>",
            f.severity,
            escape(&f.rule_id),
            f.severity,
            f.confidence,
            escape(&f.message)
        );
        if let Some(loc) = &f.location {
            let _ = writeln!(
                out,
                "<code>{}:{}:{}</code>",
                escape(&loc.file.to_string_lossy()),
                loc.line,
                loc.column
            );
        }
        let _ = writeln!(out, "<p><b>Suggested fix</b> {}</p>", escape(&f.fix_hint));
        for url in &f.source_urls {
            if url.starts_with("https://") {
                let link = escape(url);
                let _ = writeln!(
                    out,
                    "<div><a rel=\"noreferrer\" href=\"{link}\">{link}</a></div>"
                );
            }
        }
        out.push_str("</article>");
    }
    out.push_str("<footer>");
    for (heading, items) in [("Notes", &report.notes), ("Limits", &report.limits)] {
        if !items.is_empty() {
            let _ = writeln!(out, "<h2>{heading}</h2><ul>");
            for item in items {
                let _ = writeln!(out, "<li>{}</li>", escape(item));
            }
            out.push_str("</ul>");
        }
    }
    out.push_str("</footer></main></body></html>\n");
    out
}
