use crate::model::{JarEntry, JarEntryContent};
use crate::proc::decode_bytes;
use std::fs::File;
use std::io::Read;

fn kind_of(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    if lower.ends_with('/') {
        return "dir";
    }
    if lower.ends_with("manifest.mf") || lower.ends_with(".mf") {
        return "config";
    }
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "yml" | "yaml" | "properties" | "json" | "xml" | "conf" | "cfg" | "ini" | "toml" | "env"
        | "txt" | "factories" | "imports" | "sql" | "sh" | "bat" | "prefs" | "service" => "config",
        "class" => "class",
        "jar" | "so" | "dll" | "dylib" => "lib",
        _ => "other",
    }
}

fn rank(kind: &str) -> u8 {
    match kind {
        "config" => 0,
        "other" => 1,
        "lib" => 3,
        "class" => 4,
        _ => 5,
    }
}

pub fn list_entries(path: &str) -> Result<Vec<JarEntry>, String> {
    let file = File::open(path).map_err(|e| format!("无法打开文件: {}", e))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("不是有效的 JAR/ZIP 文件: {}", e))?;
    let mut items: Vec<JarEntry> = Vec::new();
    for i in 0..archive.len() {
        let entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let name = entry.name().to_string();
        let is_dir = entry.is_dir();
        items.push(JarEntry {
            kind: kind_of(&name).to_string(),
            name,
            size: entry.size(),
            is_dir,
        });
    }
    items.sort_by(|a, b| {
        rank(&a.kind)
            .cmp(&rank(&b.kind))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(items)
}

pub fn read_entry(path: &str, name: &str, max_bytes: usize) -> Result<JarEntryContent, String> {
    let file = File::open(path).map_err(|e| format!("无法打开文件: {}", e))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("不是有效的 JAR/ZIP 文件: {}", e))?;
    let entry = archive
        .by_name(name)
        .map_err(|_| format!("JAR 中不存在条目: {}", name))?;
    let size = entry.size();
    let max = if max_bytes == 0 { 512 * 1024 } else { max_bytes };
    let mut buf: Vec<u8> = Vec::new();
    entry
        .take(max as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取条目失败: {}", e))?;
    let truncated = buf.len() > max;
    if truncated {
        buf.truncate(max);
    }
    let (text, encoding) = decode_bytes(&buf);
    Ok(JarEntryContent {
        name: name.to_string(),
        content: text,
        size,
        truncated,
        binary: encoding == "binary",
        encoding: encoding.to_string(),
    })
}

/// 从配置文件名里认 profile：`application-dev.yml` → `dev`
fn profile_from_file_name(base: &str) -> Option<String> {
    let lower = base.to_lowercase();
    let stem = lower
        .strip_suffix(".yml")
        .or_else(|| lower.strip_suffix(".yaml"))
        .or_else(|| lower.strip_suffix(".properties"))
        .or_else(|| lower.strip_suffix(".conf"))
        .or_else(|| lower.strip_suffix(".xml"))
        .unwrap_or(&lower);
    for prefix in ["application-", "bootstrap-"] {
        if let Some(rest) = stem.strip_prefix(prefix) {
            let p = rest.trim();
            if !p.is_empty() {
                return Some(p.to_string());
            }
        }
    }
    None
}

/// 取 `key: value` / `key=value` 里的 value 部分
fn value_after_key(line: &str, key: &str) -> Option<String> {
    let idx = line.find(key)?;
    let rest = line[idx + key.len()..].trim_start();
    let rest = rest
        .strip_prefix(':')
        .or_else(|| rest.strip_prefix('='))
        .unwrap_or(rest);
    let v = rest.trim();
    if v.is_empty() {
        None
    } else {
        Some(v.trim_matches('"').trim_matches('\'').to_string())
    }
}

/// 把 `dev,test` 这样的值拆开
fn push_profile_list(out: &mut Vec<String>, raw: &str) {
    for part in raw.split(',') {
        let p = part.trim().trim_matches('"').trim_matches('\'');
        if p.is_empty() || p.starts_with("${") {
            continue;
        }
        if !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    }
}

/// 从配置文本里找 spring.profiles.active / include。
/// 同时支持 `spring.profiles.active: dev` 这种一行写法，
/// 以及 YAML 里 spring → profiles → active 的嵌套写法。
fn parse_active_profiles(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut in_spring = false;
    let mut spring_indent = 0usize;
    let mut in_profiles = false;
    let mut profiles_indent = 0usize;

    for raw in text.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        let indent = line.len() - line.trim_start().len();

        // 一行写法：spring.profiles.active: dev / spring.profiles.active=dev
        if let Some(v) = value_after_key(trimmed, "spring.profiles.active")
            .or_else(|| value_after_key(trimmed, "spring.profiles.include"))
        {
            push_profile_list(&mut out, &v);
            continue;
        }

        if trimmed == "spring:" {
            in_spring = true;
            spring_indent = indent;
            in_profiles = false;
            continue;
        }
        if in_spring && indent <= spring_indent {
            in_spring = false;
            in_profiles = false;
        }
        if in_spring && trimmed == "profiles:" {
            in_profiles = true;
            profiles_indent = indent;
            continue;
        }
        if in_profiles && indent <= profiles_indent {
            in_profiles = false;
        }
        if in_profiles {
            if let Some((k, v)) = trimmed.split_once(':') {
                let k = k.trim();
                if k == "active" || k == "include" {
                    push_profile_list(&mut out, v);
                }
            }
        }
    }
    out
}

/// 探测 JAR 里可用的 profile：
/// 1) 带 profile 的配置文件名（application-dev.yml / bootstrap-test.properties …）
/// 2) 主配置里写死的 spring.profiles.active / include
pub fn list_profiles(path: &str) -> Result<Vec<String>, String> {
    let file = File::open(path).map_err(|e| format!("无法打开文件: {}", e))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("不是有效的 JAR/ZIP 文件: {}", e))?;
    let mut found: Vec<String> = Vec::new();

    for i in 0..archive.len() {
        let entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let base = name.rsplit('/').next().unwrap_or("").to_string();
        if let Some(p) = profile_from_file_name(&base) {
            if !found.iter().any(|x| x == &p) {
                found.push(p);
            }
        }
    }

    // 主配置里写死的 profile
    for i in 0..archive.len() {
        let mut entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let base = name.rsplit('/').next().unwrap_or("").to_lowercase();
        if !matches!(
            base.as_str(),
            "application.yml"
                | "application.yaml"
                | "application.properties"
                | "bootstrap.yml"
                | "bootstrap.yaml"
                | "bootstrap.properties"
        ) {
            continue;
        }
        let mut buf = Vec::new();
        if entry.read_to_end(&mut buf).is_err() {
            continue;
        }
        let (text, _) = crate::proc::decode_bytes(&buf);
        for p in parse_active_profiles(&text) {
            if !found.iter().any(|x| x == &p) {
                found.push(p);
            }
        }
    }

    found.sort();
    Ok(found)
}

/// 从配置文件文本里读日志路径：支持 properties 的 `logging.file.name=`,
/// yml 里 `logging: → file: → name/path` 的嵌套写法，以及 logback 的 `<file>`。
fn parse_log_paths(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |v: &str| {
        let v = v.trim().trim_matches(|c| c == '"' || c == '\'' || c == ';').trim();
        if v.is_empty() || v.contains("${") {
            return;
        }
        if !out.iter().any(|x| x == v) {
            out.push(v.to_string());
        }
    };

    // 嵌套层级：logging → file
    let mut logging_indent: Option<usize> = None;
    let mut file_indent: Option<usize> = None;

    for raw in text.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();

        // properties 的 key=value，以及 yml 里偶尔出现的点号写法
        let lower = trimmed.to_lowercase();
        if lower.starts_with("logging.file.name")
            || lower.starts_with("logging.file.path")
            || (lower.starts_with("logging.file")
                && (lower.contains('=') || lower.starts_with("logging.file:")))
        {
            if let Some((_, v)) = trimmed.split_once(['=', ':']) {
                push(v);
            }
            continue;
        }

        // logback.xml
        if lower.contains("<file>") {
            if let Some(v) = trimmed
                .split("<file>")
                .nth(1)
                .and_then(|s| s.split("</file>").next())
            {
                push(v);
            }
            continue;
        }

        if trimmed == "logging:" || trimmed.starts_with("logging: ") {
            logging_indent = Some(indent);
            file_indent = None;
            let rest = trimmed.trim_start_matches("logging:").trim();
            if !rest.is_empty() {
                continue;
            }
            continue;
        }
        match logging_indent {
            Some(li) => {
                if indent <= li {
                    logging_indent = None;
                    file_indent = None;
                    continue;
                }
                if trimmed.starts_with("file:") {
                    let rest = trimmed.trim_start_matches("file:").trim();
                    if !rest.is_empty() {
                        push(rest);
                        file_indent = None;
                    } else {
                        file_indent = Some(indent);
                    }
                    continue;
                }
                if let Some(fi) = file_indent {
                    if indent <= fi {
                        file_indent = None;
                        continue;
                    }
                    if let Some((k, v)) = trimmed.split_once(':') {
                        let k = k.trim().to_lowercase();
                        if k == "name" || k == "path" {
                            push(v);
                        }
                    }
                }
            }
            None => {}
        }
    }
    out
}

/// 从 JAR 的配置里推断日志文件路径。服务不是 JarBox 启动时，这是最可靠的线索：
/// 运维一般会在 application.yml 或启动参数里写死 logging.file.name。
pub fn log_path_hints(jar_path: &str) -> Vec<String> {
    let entries = match list_entries(jar_path) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };
    let mut out: Vec<String> = Vec::new();
    for e in entries {
        if e.is_dir {
            continue;
        }
        let lower = e.name.to_lowercase();
        let base = lower.rsplit('/').next().unwrap_or("");
        let want = (base.starts_with("application")
            || base.starts_with("bootstrap")
            || base.starts_with("logback")
            || base.starts_with("log4j"))
            && (base.ends_with(".yml")
                || base.ends_with(".yaml")
                || base.ends_with(".properties")
                || base.ends_with(".xml"));
        if !want {
            continue;
        }
        let text = match read_entry(jar_path, &e.name, 256 * 1024) {
            Ok(c) if !c.binary => c.content,
            _ => continue,
        };
        for v in parse_log_paths(&text) {
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn sample_jar(tag: &str) -> std::path::PathBuf {
        let bytes = include_bytes!("../../testdata/jars-demo.jar");
        let path = std::env::temp_dir().join(format!("jarbox-test-{}.jar", tag));
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(bytes).unwrap();
        path
    }

    #[test]
    fn lists_config_entries_first() {
        let p = sample_jar("list");
        let entries = list_entries(p.to_str().unwrap()).unwrap();
        assert!(!entries.is_empty());
        assert_eq!(entries[0].kind, "config", "配置文件应排在最前面");
        assert!(entries.iter().any(|e| e.name.ends_with("application.properties")));
        assert!(entries.iter().any(|e| e.name.ends_with("DemoApp.class")));
    }

    #[test]
    fn reads_text_entry() {
        let p = sample_jar("read");
        let c = read_entry(p.to_str().unwrap(), "application.properties", 0).unwrap();
        assert!(!c.binary);
        assert!(c.content.contains("server.port=8080"));
    }

    #[test]
    fn rejects_non_zip() {
        let p = std::env::temp_dir().join("jarbox-bad.jar");
        std::fs::write(&p, b"not a zip").unwrap();
        assert!(list_entries(p.to_str().unwrap()).is_err());
    }

    #[test]
    fn finds_profile_in_file_name() {
        assert_eq!(profile_from_file_name("application-dev.yml").as_deref(), Some("dev"));
        assert_eq!(profile_from_file_name("application-prod.yaml").as_deref(), Some("prod"));
        assert_eq!(
            profile_from_file_name("bootstrap-test.properties").as_deref(),
            Some("test")
        );
        // 不带 profile 的普通配置不算
        assert!(profile_from_file_name("application.yml").is_none());
        assert!(profile_from_file_name("application.properties").is_none());
    }

    #[test]
    fn parses_active_profile_from_yaml() {
        let text = "spring:\n  profiles:\n    active: dev\n  application:\n    name: demo\n";
        assert_eq!(parse_active_profiles(text), vec!["dev".to_string()]);
    }

    #[test]
    fn parses_active_profile_inline_and_properties() {
        let yml = "spring.profiles.active: dev, test\n";
        assert_eq!(
            parse_active_profiles(yml),
            vec!["dev".to_string(), "test".to_string()]
        );
        let props = "server.port=8080\nspring.profiles.active=prod\n";
        assert_eq!(parse_active_profiles(props), vec!["prod".to_string()]);
        // 注释里的不算
        assert!(parse_active_profiles("# spring.profiles.active: dev\n").is_empty());
        // 占位符忽略
        assert!(parse_active_profiles("spring.profiles.active: ${PROFILE}\n").is_empty());
    }

    #[test]
    fn lists_profiles_of_a_jar() {
        // 现造一个带 profile 的 jar：文件名带 profile 的配置 + 主配置里写死的 active
        let path = std::env::temp_dir().join(format!("jarbox-prof-{}.jar", uuid::Uuid::new_v4()));
        {
            let f = std::fs::File::create(&path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            for (name, body) in [
                (
                    "BOOT-INF/classes/application-dev.yml",
                    "server:\n  port: 8081\n",
                ),
                (
                    "BOOT-INF/classes/application-prod.yml",
                    "server:\n  port: 8082\n",
                ),
                ("BOOT-INF/classes/application.yml", "spring:\n  profiles:\n    active: dev\n"),
            ] {
                zw.start_file(name, opts).unwrap();
                std::io::Write::write_all(&mut zw, body.as_bytes()).unwrap();
            }
            zw.finish().unwrap();
        }

        let profiles = list_profiles(path.to_str().unwrap()).unwrap();
        assert!(profiles.contains(&"dev".to_string()), "{:?}", profiles);
        assert!(profiles.contains(&"prod".to_string()), "{:?}", profiles);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reads_log_paths_from_properties_and_yml() {
        // properties 的两种写法
        let props = "logging.file.name=D:\\\\logs\\\\crm.log\nlogging.file.path=./logs\n";
        let got = parse_log_paths(props);
        assert!(got.iter().any(|p| p.ends_with("crm.log")), "{:?}", got);
        assert!(got.iter().any(|p| p == "./logs"), "{:?}", got);

        // yml 的嵌套写法
        let yml = "server:\n  port: 8080\nlogging:\n  file:\n    name: /var/log/app/crm.log\n  level:\n    root: info\n";
        let got = parse_log_paths(yml);
        assert_eq!(got, vec!["/var/log/app/crm.log".to_string()], "{:?}", got);

        // file 直接给路径（logging.file: xxx）
        let inline = "logging:\n  file: ./out/app.log\n";
        assert_eq!(parse_log_paths(inline), vec!["./out/app.log".to_string()]);

        // 占位符不猜
        assert!(parse_log_paths("logging.file.name=${LOG_DIR}/app.log").is_empty());
    }

    #[test]
    fn finds_log_paths_inside_a_jar() {
        let path = std::env::temp_dir().join(format!("jarbox-log-{}.jar", uuid::Uuid::new_v4()));
        {
            let f = std::fs::File::create(&path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("BOOT-INF/classes/application.yml", opts).unwrap();
            std::io::Write::write_all(
                &mut zw,
                b"logging:\n  file:\n    name: D:\\\\jarbox\\\\hz\\\\logs\\\\crm.log\n",
            )
            .unwrap();
            zw.finish().unwrap();
        }
        let hints = log_path_hints(path.to_str().unwrap());
        assert!(
            hints.iter().any(|p| p.ends_with("crm.log")),
            "{:?}",
            hints
        );
        let _ = std::fs::remove_file(&path);
    }
}
