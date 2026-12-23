use std::fs;
use std::io;
use std::path::Path;

#[derive(Debug, Clone)]
enum IniLine {
    Raw(String),
    Section {
        name: String,
        raw: String,
    },
    KeyValue {
        section: String,
        key: String,
        value: String,
    },
}

/// Lossless, order-preserving INI document compatible with Windows/AHK IniRead & IniWrite.
/// Preserves unknown sections, blank lines, and comments across round-trip saves.
#[derive(Debug, Clone, Default)]
pub struct IniDocument {
    lines: Vec<IniLine>,
    line_ending: &'static str,
}

impl IniDocument {
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            line_ending: "\r\n",
        }
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let bytes = fs::read(path)?;
        let text = decode_ini_bytes(&bytes);
        Ok(Self::parse(&text))
    }

    pub fn parse(text: &str) -> Self {
        let line_ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut lines = Vec::new();
        let mut current_section = String::new();

        for raw_line in text.split('\n') {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            let trimmed = line.trim();

            if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
                lines.push(IniLine::Raw(line.to_string()));
                continue;
            }

            if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
                let name = trimmed[1..trimmed.len() - 1].trim().to_string();
                current_section = name.clone();
                lines.push(IniLine::Section {
                    name,
                    raw: line.to_string(),
                });
                continue;
            }

            if let Some(eq_idx) = line.find('=') {
                let key = line[..eq_idx].trim().to_string();
                let value = line[eq_idx + 1..].trim().to_string();
                if !key.is_empty() {
                    lines.push(IniLine::KeyValue {
                        section: current_section.clone(),
                        key,
                        value,
                    });
                    continue;
                }
            }

            lines.push(IniLine::Raw(line.to_string()));
        }

        Self { lines, line_ending }
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        for line in &self.lines {
            if let IniLine::KeyValue {
                section: s,
                key: k,
                value,
            } = line
            {
                if s.eq_ignore_ascii_case(section) && k.eq_ignore_ascii_case(key) {
                    return Some(value.as_str());
                }
            }
        }
        None
    }

    pub fn get_or(&self, section: &str, key: &str, default: &str) -> String {
        self.get(section, key)
            .map(|s| s.to_string())
            .unwrap_or_else(|| default.to_string())
    }

    pub fn has_section(&self, section: &str) -> bool {
        self.lines.iter().any(|l| match l {
            IniLine::Section { name, .. } => name.eq_ignore_ascii_case(section),
            _ => false,
        })
    }

    pub fn section_keys(&self, section: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for line in &self.lines {
            if let IniLine::KeyValue {
                section: s,
                key,
                value,
            } = line
            {
                if s.eq_ignore_ascii_case(section) {
                    out.push((key.clone(), value.clone()));
                }
            }
        }
        out
    }

    pub fn set(&mut self, section: &str, key: &str, value: impl Into<String>) {
        let value = value.into();

        // 1. Update existing key in place if present.
        for line in &mut self.lines {
            if let IniLine::KeyValue {
                section: s,
                key: k,
                value: v,
            } = line
            {
                if s.eq_ignore_ascii_case(section) && k.eq_ignore_ascii_case(key) {
                    *v = value;
                    return;
                }
            }
        }

        // 2. Insert at the end of the existing section (before trailing blank lines if possible).
        let mut section_start = None;
        let mut section_end = self.lines.len();
        for (idx, line) in self.lines.iter().enumerate() {
            if let IniLine::Section { name, .. } = line {
                if section_start.is_some() {
                    section_end = idx;
                    break;
                }
                if name.eq_ignore_ascii_case(section) {
                    section_start = Some(idx);
                }
            }
        }

        if let Some(start) = section_start {
            let mut insert_at = section_end;
            while insert_at > start + 1 {
                match &self.lines[insert_at - 1] {
                    IniLine::Raw(r) if r.trim().is_empty() => insert_at -= 1,
                    _ => break,
                }
            }
            let canonical_section = match &self.lines[start] {
                IniLine::Section { name, .. } => name.clone(),
                _ => section.to_string(),
            };
            self.lines.insert(
                insert_at,
                IniLine::KeyValue {
                    section: canonical_section,
                    key: key.to_string(),
                    value,
                },
            );
            return;
        }

        // 3. Append new section.
        if let Some(last) = self.lines.last() {
            let needs_blank = match last {
                IniLine::Raw(r) => !r.trim().is_empty(),
                _ => true,
            };
            if needs_blank {
                self.lines.push(IniLine::Raw(String::new()));
            }
        }
        self.lines.push(IniLine::Section {
            name: section.to_string(),
            raw: format!("[{section}]"),
        });
        self.lines.push(IniLine::KeyValue {
            section: section.to_string(),
            key: key.to_string(),
            value,
        });
    }

    pub fn delete_key(&mut self, section: &str, key: &str) -> bool {
        let before = self.lines.len();
        self.lines.retain(|line| match line {
            IniLine::KeyValue {
                section: s, key: k, ..
            } => !(s.eq_ignore_ascii_case(section) && k.eq_ignore_ascii_case(key)),
            _ => true,
        });
        self.lines.len() != before
    }

    pub fn delete_section(&mut self, section: &str) -> bool {
        let before = self.lines.len();
        let mut skipping = false;
        self.lines.retain(|line| match line {
            IniLine::Section { name, .. } => {
                if name.eq_ignore_ascii_case(section) {
                    skipping = true;
                    false
                } else {
                    skipping = false;
                    true
                }
            }
            IniLine::KeyValue { section: s, .. } => !s.eq_ignore_ascii_case(section),
            IniLine::Raw(_) => !skipping,
        });
        self.lines.len() != before
    }

    pub fn to_ini_string(&self) -> String {
        let mut out = String::new();
        for (idx, line) in self.lines.iter().enumerate() {
            if idx > 0 {
                out.push_str(self.line_ending);
            }
            match line {
                IniLine::Raw(r) => out.push_str(r),
                IniLine::Section { raw, .. } => out.push_str(raw),
                IniLine::KeyValue { key, value, .. } => {
                    out.push_str(key);
                    out.push('=');
                    out.push_str(value);
                }
            }
        }
        out
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                fs::create_dir_all(parent)?;
            }
        }
        fs::write(path, self.to_ini_string())
    }
}

fn decode_ini_bytes(bytes: &[u8]) -> String {
    // UTF-16LE BOM (used by AutoHotkey IniWrite in many setups)
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    // UTF-8 BOM
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}
