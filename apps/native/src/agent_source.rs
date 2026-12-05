use quota_core::config::{AccountConfig, HarnessConfig};
use serde::Deserialize;

use crate::{
    i18n,
    model::{AccountForm, HarnessKind},
};

pub const MAX_BYTES: usize = 32 * 1024;
pub const EXAMPLE: &str = r#"{
  "type": "quotamochi.source",
  "schemaVersion": 1,
  "account": {"id": "my-tool", "name": "My Agent", "provider": "my-tool"},
  "harness": {"kind": "file", "path": "C:/Tools/my-tool/usage.json"}
}"#;

pub fn instructions() -> String {
    format!("{}\n\n{EXAMPLE}\n\n{}", i18n::text(
        "请为 QuotaMochi 接入这个工具的用量。输出一份可粘贴的 JSON 配置，遵循下面示例。工具返回的数据须符合 QuotaSnapshot v1，且 account.id 和 account.provider 必须与配置一致。请用实际可访问的位置替换示例路径。",
        "Connect this tool's usage to QuotaMochi. Return one pasteable JSON configuration using the example. The tool must return QuotaSnapshot v1, with account.id and account.provider matching this configuration. Replace the example path with an accessible location.",
    ), i18n::text(
        r#"也支持 {"kind":"http","url":"https://…","authHeaderEnv":"OPTIONAL_ENV_NAME"} 或 {"kind":"cli","executable":"C:/Tools/quota.exe","args":["--usage"]}。密钥留在系统或环境变量中。快照格式可通过 aqd source templates --json 查看。"#,
        r#"Also supported: {"kind":"http","url":"https://…","authHeaderEnv":"OPTIONAL_ENV_NAME"} or {"kind":"cli","executable":"C:/Tools/quota.exe","args":["--usage"]}. Keep keys in system storage or environment variables. Use aqd source templates --json for the snapshot format."#,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Source {
    #[serde(rename = "type")]
    kind: String,
    schema_version: u8,
    account: Identity,
    harness: HarnessConfig,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    id: String,
    name: String,
    provider: String,
}

pub fn parse(text: &str, existing: &[AccountConfig]) -> Result<AccountConfig, String> {
    let invalid = || {
        i18n::text(
            "请粘贴一份 QuotaMochi 来源 JSON。",
            "Paste one QuotaMochi source JSON object.",
        )
        .to_owned()
    };
    if text.len() > MAX_BYTES {
        return Err(i18n::text(
            "来源配置超过 32 KiB。",
            "The source configuration exceeds 32 KiB.",
        )
        .into());
    }
    let text = text.trim().trim_start_matches('\u{feff}').trim();
    let json = if let Some(fence) = text.strip_prefix("```") {
        let (language, body) = fence.split_once('\n').ok_or_else(invalid)?;
        if !matches!(language.trim(), "" | "json") {
            return Err(invalid());
        }
        body.trim_end().strip_suffix("```").ok_or_else(invalid)?
    } else {
        text
    };
    let source: Source = serde_json::from_str(json).map_err(|_| invalid())?;
    if source.kind != "quotamochi.source" || source.schema_version != 1 {
        return Err(i18n::text(
            "此来源配置版本暂不支持。",
            "This source configuration version is unsupported.",
        )
        .into());
    }
    let mut form = AccountForm::new_for_provider("harness");
    form.manual_source = true;
    form.id = source.account.id;
    form.alias = source.account.name.chars().take(20).collect();
    form.name = source.account.name;
    form.custom_provider = source.account.provider;
    match source.harness {
        HarnessConfig::File { path } => {
            form.harness_kind = HarnessKind::File;
            form.harness_file = path.to_string_lossy().into_owned();
        }
        HarnessConfig::Http {
            url,
            auth_header_env,
        } => {
            form.harness_kind = HarnessKind::Http;
            form.harness_url = url;
            form.harness_auth_env = auth_header_env.unwrap_or_default();
        }
        HarnessConfig::Cli { executable, args } => {
            form.harness_kind = HarnessKind::Cli;
            form.harness_executable = executable.to_string_lossy().into_owned();
            form.harness_args = serde_json::to_string(&args).map_err(|_| invalid())?;
        }
    }
    form.build_config(existing).map(|(config, _)| config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_one_document_and_rejects_credentials_and_builtin_identity() {
        let fenced = format!("```json\r\n{EXAMPLE}\r\n```");
        let config = parse(&fenced, &[]).unwrap();
        assert_eq!(config.account.id, "my-tool");
        assert!(matches!(config.harness, Some(HarnessConfig::File { .. })));
        assert!(parse(&format!("{EXAMPLE}\n{EXAMPLE}"), &[]).is_err());
        assert!(parse(&EXAMPLE.replace("\"path\"", "\"apiKey\""), &[]).is_err());
        assert!(parse(
            &EXAMPLE.replace("\"provider\": \"my-tool\"", "\"provider\": \"deepseek\""),
            &[]
        )
        .is_err());
    }
}
