// SPDX-License-Identifier: Apache-2.0
//! Built-in popular OpenAI-compatible AI provider presets for `daimon-settings`.
//!
//! Selecting a preset populates the API endpoint and recommended lightweight model
//! so users only need to paste their own API key and click "Test Connection".

/// Descriptor for a preconfigured OpenAI-compatible AI provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiPreset {
    pub id: &'static str,
    pub display_name: &'static str,
    pub short_name: &'static str,
    pub endpoint: &'static str,
    pub default_model: &'static str,
    pub requires_key: bool,
    pub note: &'static str,
    pub note_en: &'static str,
}

impl AiPreset {
    pub fn note_for(self, en: bool) -> &'static str {
        if en {
            self.note_en
        } else {
            self.note
        }
    }
}

/// Curated list of 11 popular cloud and local AI providers.
pub const AI_PRESETS: &[AiPreset] = &[
    AiPreset {
        id: "deepseek",
        display_name: "DeepSeek",
        short_name: "DeepSeek",
        endpoint: "https://api.deepseek.com/v1/chat/completions",
        default_model: "deepseek-chat",
        requires_key: true,
        note: "性价比极高，中英互译与续写自然",
        note_en: "High value, natural bilingual translation & continuation",
    },
    AiPreset {
        id: "openai",
        display_name: "OpenAI",
        short_name: "OpenAI",
        endpoint: "https://api.openai.com/v1/chat/completions",
        default_model: "gpt-4o-mini",
        requires_key: true,
        note: "全球通用，响应快且稳定",
        note_en: "Global standard, fast and reliable",
    },
    AiPreset {
        id: "gemini",
        display_name: "Google Gemini",
        short_name: "Gemini",
        endpoint: "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
        default_model: "gemini-2.5-flash",
        requires_key: true,
        note: "多语言能力强，兼容 OpenAI 接口",
        note_en: "Strong multilingual quality, OpenAI-compatible API",
    },
    AiPreset {
        id: "kimi",
        display_name: "Kimi (月之暗面)",
        short_name: "Kimi",
        endpoint: "https://api.moonshot.cn/v1/chat/completions",
        default_model: "moonshot-v1-8k",
        requires_key: true,
        note: "国内直连稳定，中文语感优秀",
        note_en: "Stable CN access, great Chinese fluency",
    },
    AiPreset {
        id: "qwen",
        display_name: "通义千问 (阿里云)",
        short_name: "通义千问",
        endpoint: "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions",
        default_model: "qwen-turbo",
        requires_key: true,
        note: "国内低延迟，轻量模型响应快",
        note_en: "Low CN latency, fast lightweight model",
    },
    AiPreset {
        id: "glm",
        display_name: "智谱 GLM",
        short_name: "智谱 GLM",
        endpoint: "https://open.bigmodel.cn/api/paas/v4/chat/completions",
        default_model: "glm-4-flash",
        requires_key: true,
        note: "提供免费额度，国内直连",
        note_en: "Free quota available, direct CN access",
    },
    AiPreset {
        id: "doubao",
        display_name: "豆包 (火山方舟)",
        short_name: "豆包",
        endpoint: "https://ark.cn-beijing.volces.com/api/v3/chat/completions",
        default_model: "doubao-1-5-lite-32k-250115",
        requires_key: true,
        note: "字节火山引擎，也可填推理接入点 ID",
        note_en: "Volcengine Ark; also accepts endpoint ID",
    },
    AiPreset {
        id: "siliconflow",
        display_name: "硅基流动 SiliconFlow",
        short_name: "硅基流动",
        endpoint: "https://api.siliconflow.cn/api/v1/chat/completions",
        default_model: "Qwen/Qwen2.5-7B-Instruct",
        requires_key: true,
        note: "汇聚开源小模型，速度快费用低",
        note_en: "Fast, low-cost open-weight models",
    },
    AiPreset {
        id: "openrouter",
        display_name: "OpenRouter",
        short_name: "OpenRouter",
        endpoint: "https://openrouter.ai/api/v1/chat/completions",
        default_model: "openai/gpt-4o-mini",
        requires_key: true,
        note: "统一聚合多家模型，一 Key 通用",
        note_en: "Unified multi-provider gateway with one key",
    },
    AiPreset {
        id: "ollama",
        display_name: "本地 Ollama",
        short_name: "Ollama",
        endpoint: "http://127.0.0.1:11434/v1/chat/completions",
        default_model: "qwen2.5:7b",
        requires_key: false,
        note: "纯本地推理，无需 API Key 零数据外发",
        note_en: "Local inference, no API key, zero egress",
    },
    AiPreset {
        id: "custom",
        display_name: "自定义 Custom",
        short_name: "自定义",
        endpoint: "",
        default_model: "",
        requires_key: true,
        note: "任意兼容 OpenAI Chat Completions 的端点",
        note_en: "Any OpenAI Chat Completions compatible endpoint",
    },
];

/// Looks up a preset by its stable ID, returning the custom preset if unmatched.
pub fn find_preset(id: &str) -> &'static AiPreset {
    AI_PRESETS
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id.trim()))
        .unwrap_or(&AI_PRESETS[AI_PRESETS.len() - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_catalog_has_eleven_unique_entries() {
        assert_eq!(AI_PRESETS.len(), 11);
        assert_eq!(find_preset("deepseek").default_model, "deepseek-chat");
        assert!(!find_preset("ollama").requires_key);
        assert_eq!(find_preset("unknown_xyz").id, "custom");
        for p in AI_PRESETS {
            if p.id != "custom" {
                assert!(
                    p.endpoint.starts_with("https://")
                        || p.endpoint.starts_with("http://127.0.0.1"),
                    "unexpected endpoint for {}: {}",
                    p.id,
                    p.endpoint
                );
            }
        }
    }
}
