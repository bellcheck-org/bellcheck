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

fn rich(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, tail)) = rest.split_once('`') {
        let Some((code, after)) = tail.split_once('`') else {
            break;
        };
        let _ = write!(result, "{}<code>{}</code>", escape(before), escape(code));
        rest = after;
    }
    result + &escape(rest)
}

/// Render a complete document without external resources.
pub fn render(report: &ScanReport) -> String {
    let mut out = String::from(include_str!("report-head.html"));
    out.push_str(include_str!("report.css"));
    out.push_str(include_str!("report-banner.html"));
    let date = report
        .started_at
        .split_once('.')
        .filter(|_| report.started_at.ends_with('Z'))
        .map_or_else(|| report.started_at.clone(), |(date, _)| format!("{date}Z"));
    let _ = write!(out, "<small>v{}</small></div><time>{}</time></nav><h1>Migration report</h1><div class=target><span>Target</span> <code>{}</code></div></div></header><main>",
        escape(&report.tool.version), escape(&date.replace('T'," ").replace('Z'," UTC")), escape(&report.target.value));
    let counts = &report.summary.findings_by_severity;
    out.push_str("<fieldset><legend>Filter findings by severity</legend>");
    for (id, label, count) in [
        ("all", "All findings", report.summary.findings_total),
        ("error", "Errors", counts.error),
        ("warn", "Warnings", counts.warn),
        ("info", "Info", counts.info),
    ] {
        let state = if id == "all" {
            "checked"
        } else if count == 0 {
            "disabled"
        } else {
            ""
        };
        let _ = write!(out, "<label class={id}><input type=radio name=severity id={id} {state}><span><i></i>{label}</span><strong>{count}</strong></label>");
    }
    out.push_str("</fieldset><div class=heading><h2>Findings</h2>");
    if report.target.kind == "path" {
        let _ = write!(
            out,
            "<span>Files scanned · {}</span>",
            report.summary.files_scanned
        );
    }
    out.push_str("</div>");
    if report.findings.is_empty() {
        out.push_str("<article class=empty><b>No findings.</b> Review the scan limits for coverage.</article>");
    }
    for (index, f) in report.findings.iter().enumerate() {
        let title =
            bellcheck_core::rules::rule_meta(&f.rule_id).map_or("Migration finding", |m| m.title);
        let checked = if index == 0 { "checked" } else { "" };
        let _ = write!(out, "<article class=\"{}\"><label class=row><input type=checkbox {checked} aria-label=\"Show details for {} finding {}\"><span class=badge>{}</span><span class=rule>{}</span><span class=description><b>{}</b>",
            f.severity,escape(&f.rule_id),index+1,f.severity,escape(&f.rule_id),escape(title));
        if let Some(loc) = &f.location {
            let _ = write!(
                out,
                "<code>{}:{}:{}</code>",
                escape(&loc.file.to_string_lossy()),
                loc.line,
                loc.column
            );
        }
        let _ = write!(out,"</span><span class=confidence>{} confidence</span><i></i></label><div class=body><p>{}</p><aside><b>Suggested fix</b><div>{}</div></aside>",f.confidence,rich(&f.message),rich(&f.fix_hint));
        for url in &f.source_urls {
            if let Some(path) = url.strip_prefix("https://") {
                let name = match path {
                    p if p.contains("upgrade-guide") => "Upgrade guide",
                    p if p.contains("releases/tag") => "SDK release",
                    p if p.contains("stellar-protocol/") => "Protocol proposal",
                    p if p.contains("soroban-rust-sdk") => "SDK guide",
                    _ => path,
                };
                let link = escape(url);
                let _ = write!(
                    out,
                    "<a rel=\"noreferrer\" href=\"{link}\" title=\"{link}\">{} ↗</a>",
                    escape(name)
                );
            }
        }
        out.push_str("</div></article>");
    }
    out.push_str("<footer>");
    for (heading, items) in [("Notes", &report.notes), ("Scan limits", &report.limits)] {
        if !items.is_empty() {
            let _ = write!(out, "<h2>{heading}</h2><ul>");
            for item in items {
                let _ = write!(out, "<li>{}</li>", rich(item));
            }
            out.push_str("</ul>");
        }
    }
    out.push_str("</footer></main></body></html>\n");
    out
}
