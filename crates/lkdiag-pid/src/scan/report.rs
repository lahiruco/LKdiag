//! The scan as one HTML file that any browser can open and print.
use super::{CodeState, FaultCode, FaultMemory, ScanEnd, ScanReport, ScannedModule};
use std::fmt::Write;

/// What the report says about itself, besides the scan.
#[derive(Debug, Clone, Default)]
pub struct About {
    pub vehicle: String,
    /// Local date and time, ready to read.
    pub when: String,
    pub adapter: String,
    /// Recorded replies, not a real car.
    pub demo: bool,
    pub credit: String,
}

fn esc(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn state(s: CodeState) -> &'static str {
    match s {
        CodeState::Active => "active now",
        CodeState::Confirmed => "confirmed",
        CodeState::Pending => "pending",
        CodeState::WarningLight => "warning light",
        CodeState::Stored => "stored",
        CodeState::Permanent => "permanent",
    }
}

fn memory(m: &ScannedModule) -> &'static str {
    match m.memory {
        FaultMemory::Read if m.codes.is_empty() => "No codes in the module's memory.",
        FaultMemory::Read => "",
        FaultMemory::NeedsSession => "Memory not read: it needs an extended diagnostic session.",
        FaultMemory::Locked => "Memory not read: locked by the manufacturer.",
        FaultMemory::NotSupported => "Memory not read: the module does not support this request.",
        FaultMemory::Refused => "Memory not read: the module refused for now.",
        FaultMemory::NoReply => "Memory not read: no reply to this request.",
        FaultMemory::Unclear => "Memory not read: the reply does not follow the standard.",
    }
}

fn rows(out: &mut String, title: &str, codes: &[FaultCode]) {
    for c in codes {
        let states: Vec<&str> = c.states.iter().map(|s| state(*s)).collect();
        let note = if c.certain { "" } else { " *" };
        let status = c.status.as_ref().map_or(String::new(), |s| format!(" ({s})"));
        let _ = write!(
            out,
            "<tr><td><b>{}</b>{note}</td><td>{}</td><td>{}{status}</td><td>{title}</td></tr>",
            esc(&c.code),
            esc(&c.raw),
            states.join(", ")
        );
    }
}

/// Everything that came from a car or a file is escaped.
pub fn html(r: &ScanReport, about: &About) -> String {
    let codes: u32 = r.modules.iter().map(|m| m.count).sum();
    let mut b = String::new();
    let _ = write!(
        b,
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>System scan, {0}</title><style>\
         body{{font:14px/1.5 system-ui,sans-serif;max-width:800px;margin:32px auto;padding:0 16px;color:#262525}}\
         h1{{font-size:24px;margin:0}}h2{{font-size:16px;margin:24px 0 4px}}small{{color:#5c5650}}p{{margin:4px 0}}\
         table{{width:100%;border-collapse:collapse}}td,th{{text-align:left;padding:4px 8px 4px 0;border-bottom:1px solid #d8d2cb;vertical-align:top}}\
         section{{break-inside:avoid}}.note{{border:1px solid #a86400;padding:8px 12px;margin:12px 0}}</style>\
         <h1>System scan</h1><p>{0}<br>{1}<br><small>{2}</small></p>",
        esc(&about.vehicle),
        esc(&about.when),
        esc(&about.adapter)
    );
    if about.demo {
        b +=
            "<p class=\"note\">Demo vehicle: recorded replies, not a real car. The recording holds no fault codes.</p>";
    }
    match r.end {
        ScanEnd::Complete => {}
        ScanEnd::Stopped => b += "<p class=\"note\">The scan was stopped early, so this report is not complete.</p>",
        ScanEnd::ConnectionLost => {
            b += "<p class=\"note\">The connection was lost during the scan, so this report is not complete.</p>";
        }
    }
    let _ = write!(b, "<p><b>Modules that answered: {}.</b>", r.modules.len());
    if !about.demo {
        let unread = r.modules.iter().filter(|m| m.memory != FaultMemory::Read).count();
        let _ = write!(b, " <b>Fault codes: {codes}.</b> Module memories that could not be read: {unread}.");
        if !r.emission_read {
            b += " No module answered the standard request for emission-related codes.";
        }
    }
    b += "</p>";
    for m in &r.modules {
        let own =
            |label: &str, t: &Option<String>| t.as_ref().map_or(String::new(), |t| format!(". {label} {}", esc(t)));
        let ext = m.ext_addr.as_ref().map_or(String::new(), |e| format!("/{}", esc(e)));
        let _ = write!(
            b,
            "<section><h2>{}</h2><p><small>{}{ext}, answers on {}{}{}</small></p>",
            m.name.as_deref().map_or_else(|| format!("Module {}{ext}", esc(&m.send_id)), esc),
            esc(&m.send_id),
            esc(&m.reply_id),
            own("It calls itself", &m.own_name),
            own("Part number", &m.part_number)
        );
        let text = [memory(m), m.detail.as_deref().unwrap_or_default()].join(" ");
        if !text.trim().is_empty() {
            let _ = write!(b, "<p>{}</p>", esc(text.trim()));
        }
        if !m.codes.is_empty() || !m.emission.is_empty() {
            b += "<table><tr><th>Code<th>As sent<th>State<th>Memory</tr>";
            rows(&mut b, "module", &m.codes);
            rows(&mut b, "standard OBD-II", &m.emission);
            b += "</table>";
        }
        b += "</section>";
    }
    if r.modules.iter().flat_map(|m| &m.codes).any(|c| !c.certain) {
        b += "<p><small>* The module does not say that its codes follow SAE. Compare the bytes as sent with the maker's documents.</small></p>";
    }
    if !r.silent.is_empty() {
        b += "<h2>No answer</h2><p>Not fitted, asleep, or at another address. LKdiag cannot tell which.</p><p><small>";
        let list: Vec<String> = r
            .silent
            .iter()
            .map(|s| {
                let ext = s.ext_addr.as_ref().map_or(String::new(), |e| format!("/{e}"));
                let name = s.name.as_ref().map_or(String::new(), |n| format!("{n} "));
                let problem = s.problem.as_ref().map_or(String::new(), |p| format!(" ({p})"));
                esc(&format!("{name}{}{ext}{problem}", s.send_id))
            })
            .collect();
        b += &list.join(", ");
        b += "</small></p>";
    }
    let _ = write!(
        b,
        "<p><small>Made by LKdiag. It only read the car and cleared nothing. It looks only at known addresses, so a car can \
         have more modules. {}</small></p></html>",
        esc(&about.credit)
    );
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_from_outside_becomes_markup() {
        let bad = "<script>\"&".to_owned();
        let r = ScanReport {
            end: ScanEnd::Stopped,
            modules: vec![ScannedModule {
                name: Some(bad.clone()),
                own_name: Some(bad.clone()),
                part_number: Some(bad.clone()),
                send_id: "7E0".into(),
                reply_id: "7E8".into(),
                ext_addr: None,
                list: crate::catalogue::ListRole::Model,
                memory: FaultMemory::Refused,
                detail: Some(bad.clone()),
                codes: vec![],
                emission: vec![],
                count: 0,
            }],
            silent: vec![],
            emission_read: true,
            planned: 2,
        };
        let about = About { vehicle: bad.clone(), when: bad.clone(), adapter: bad.clone(), demo: true, credit: bad };
        let page = html(&r, &about);
        assert!(!page.contains("<script") && page.contains("&lt;script&gt;&quot;&amp;"));
        assert!(page.contains("not complete") && page.contains("not a real car"));
    }
}
