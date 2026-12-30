//! The print assistant's settings (`PRINT_ASSISTANT_*`, `ANTHROPIC_API_KEY`, `ELEVENLABS_*`),
//! resolved once at boot into an `Option`: `None` is "off", and nothing half-configured exists.

/// Default daily requests one account may make.
pub const DEFAULT_USER_DAILY_LIMIT: u32 = 30;
/// Default daily requests the whole deployment may make.
pub const DEFAULT_DAILY_LIMIT: u32 = 500;
/// Default daily voice clips one account may have transcribed.
pub const DEFAULT_VOICE_USER_DAILY_LIMIT: u32 = 30;
/// Default daily voice clips the whole deployment may have transcribed.
pub const DEFAULT_VOICE_DAILY_LIMIT: u32 = 500;
/// The batch speech-to-text model used when `ELEVENLABS_STT_MODEL` is unset — the one
/// ElevenLabs recommends for recorded audio.
pub const DEFAULT_STT_MODEL: &str = "scribe_v3";

/// The daily caps of one paid service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyLimits {
    pub per_user: u32,
    /// Across every account and every instance of the deployment.
    pub total: u32,
}

/// The assistant, switched on and complete. `Debug` redacts the key.
#[derive(Clone)]
pub struct PrintAssistantConfig {
    /// Anthropic API key (`ANTHROPIC_API_KEY`). Secret.
    pub api_key: String,
    /// The Claude model id (`PRINT_ASSISTANT_MODEL`): required, never defaulted.
    pub model: String,
    pub limits: DailyLimits,
    pub voice: VoiceConfig,
}

/// The assistant's speech-to-text (ElevenLabs). `Debug` redacts the key.
#[derive(Clone)]
pub struct VoiceConfig {
    /// ElevenLabs API key (`ELEVENLABS_API_KEY`). Secret.
    pub api_key: String,
    pub model: String,
    pub limits: DailyLimits,
}

impl std::fmt::Debug for PrintAssistantConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrintAssistantConfig")
            .field("api_key", &"[redacted]")
            .field("model", &self.model)
            .field("limits", &self.limits)
            .field("voice", &self.voice)
            .finish()
    }
}

impl std::fmt::Debug for VoiceConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceConfig")
            .field("api_key", &"[redacted]")
            .field("model", &self.model)
            .field("limits", &self.limits)
            .finish()
    }
}

/// The raw environment values the settings are resolved from (`None` = unset or blank).
#[derive(Default, Clone, Copy)]
pub struct RawSettings<'a> {
    pub enabled: bool,
    pub printers_enabled: bool,
    pub life_devices_enabled: bool,
    pub anthropic_api_key: Option<&'a str>,
    pub model: Option<&'a str>,
    pub user_daily_limit: Option<&'a str>,
    pub daily_limit: Option<&'a str>,
    pub elevenlabs_api_key: Option<&'a str>,
    pub stt_model: Option<&'a str>,
    pub voice_user_daily_limit: Option<&'a str>,
    pub voice_daily_limit: Option<&'a str>,
}

/// Resolve the settings. Off = `Ok(None)` whatever else is set; on but incomplete is an error
/// naming the variable to set (no value is ever echoed). A spend cap that is set must be a
/// whole number of at least 1: a typo is refused rather than quietly replaced by the default,
/// because the cap is what bounds the bill. Pure, so the boot check is unit-testable;
/// `Config::from_env` turns `Err` into a startup panic.
pub fn resolve(raw: RawSettings<'_>) -> Result<Option<PrintAssistantConfig>, String> {
    if !raw.enabled {
        return Ok(None);
    }
    if !raw.printers_enabled {
        return Err(
            "PRINT_ASSISTANT_ENABLED is on but PRINTERS_ENABLED is not. The print assistant \
             proposes prints for a paired printer: set PRINTERS_ENABLED=true too, or turn \
             PRINT_ASSISTANT_ENABLED off."
                .to_string(),
        );
    }
    if !raw.life_devices_enabled {
        return Err(
            "PRINT_ASSISTANT_ENABLED is on but LIFE_DEVICES_ENABLED is not. The print assistant \
             is asked by voice from a paired life counter, and nowhere else: set \
             LIFE_DEVICES_ENABLED=true too, or turn PRINT_ASSISTANT_ENABLED off."
                .to_string(),
        );
    }
    let api_key = trimmed(raw.anthropic_api_key).ok_or(
        "PRINT_ASSISTANT_ENABLED is on but ANTHROPIC_API_KEY is not set. Set the Anthropic API \
         key the print assistant calls Claude with, or turn PRINT_ASSISTANT_ENABLED off.",
    )?;
    let model = trimmed(raw.model).ok_or(
        "PRINT_ASSISTANT_ENABLED is on but PRINT_ASSISTANT_MODEL is not set. There is no \
         default: set it to a current Claude model id from \
         https://platform.claude.com/docs/en/about-claude/models/overview, or turn \
         PRINT_ASSISTANT_ENABLED off.",
    )?;
    let voice_api_key = trimmed(raw.elevenlabs_api_key).ok_or(
        "PRINT_ASSISTANT_ENABLED is on but ELEVENLABS_API_KEY is not set. The print assistant is \
         only ever spoken to: set the ElevenLabs API key it transcribes speech with, or turn \
         PRINT_ASSISTANT_ENABLED off.",
    )?;
    let limits = DailyLimits {
        per_user: limit(
            "PRINT_ASSISTANT_USER_DAILY_LIMIT",
            raw.user_daily_limit,
            DEFAULT_USER_DAILY_LIMIT,
        )?,
        total: limit(
            "PRINT_ASSISTANT_DAILY_LIMIT",
            raw.daily_limit,
            DEFAULT_DAILY_LIMIT,
        )?,
    };
    let voice = VoiceConfig {
        api_key: voice_api_key,
        model: trimmed(raw.stt_model).unwrap_or_else(|| DEFAULT_STT_MODEL.to_string()),
        limits: DailyLimits {
            per_user: limit(
                "PRINT_ASSISTANT_VOICE_USER_DAILY_LIMIT",
                raw.voice_user_daily_limit,
                DEFAULT_VOICE_USER_DAILY_LIMIT,
            )?,
            total: limit(
                "PRINT_ASSISTANT_VOICE_DAILY_LIMIT",
                raw.voice_daily_limit,
                DEFAULT_VOICE_DAILY_LIMIT,
            )?,
        },
    };
    Ok(Some(PrintAssistantConfig {
        api_key,
        model,
        limits,
        voice,
    }))
}

fn trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn limit(name: &str, raw: Option<&str>, default: u32) -> Result<u32, String> {
    match trimmed(raw) {
        None => Ok(default),
        Some(value) => value
            .parse::<u32>()
            .ok()
            .filter(|limit| *limit >= 1)
            .ok_or_else(|| {
                format!("{name} must be a whole number of at least 1 (or unset for {default}).")
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn complete() -> RawSettings<'static> {
        RawSettings {
            enabled: true,
            printers_enabled: true,
            life_devices_enabled: true,
            anthropic_api_key: Some("sk-secret"),
            model: Some("test-model"),
            elevenlabs_api_key: Some("el-secret"),
            ..RawSettings::default()
        }
    }

    #[test]
    fn off_is_none_whatever_else_is_set() {
        let raw = RawSettings {
            enabled: false,
            daily_limit: Some("nonsense"),
            ..complete()
        };
        assert!(resolve(raw).unwrap().is_none());
    }

    #[test]
    fn on_needs_every_part_of_a_spoken_print() {
        for (raw, name) in [
            (
                RawSettings {
                    printers_enabled: false,
                    ..complete()
                },
                "PRINTERS_ENABLED is not",
            ),
            (
                RawSettings {
                    life_devices_enabled: false,
                    ..complete()
                },
                "LIFE_DEVICES_ENABLED is not",
            ),
            (
                RawSettings {
                    anthropic_api_key: None,
                    ..complete()
                },
                "ANTHROPIC_API_KEY",
            ),
            (
                RawSettings {
                    anthropic_api_key: Some("  "),
                    ..complete()
                },
                "ANTHROPIC_API_KEY",
            ),
            (
                RawSettings {
                    model: None,
                    ..complete()
                },
                "PRINT_ASSISTANT_MODEL",
            ),
            (
                RawSettings {
                    elevenlabs_api_key: None,
                    ..complete()
                },
                "ELEVENLABS_API_KEY",
            ),
            (
                RawSettings {
                    elevenlabs_api_key: Some(" \n"),
                    ..complete()
                },
                "ELEVENLABS_API_KEY",
            ),
        ] {
            let message = resolve(raw).expect_err(name);
            assert!(message.contains(name), "{message}");
            assert!(message.contains("turn PRINT_ASSISTANT_ENABLED off"));
            assert!(!message.contains("-secret"), "{message}");
        }
    }

    #[test]
    fn defaults_fill_the_caps() {
        let config = resolve(complete()).unwrap().unwrap();
        assert_eq!(config.model, "test-model");
        assert_eq!(
            config.limits,
            DailyLimits {
                per_user: 30,
                total: 500
            }
        );

        let config = resolve(RawSettings {
            elevenlabs_api_key: Some(" el-secret\n"),
            voice_user_daily_limit: Some("7"),
            ..complete()
        })
        .unwrap()
        .unwrap();
        let voice = config.voice;
        assert_eq!(voice.api_key, "el-secret");
        assert_eq!(voice.model, DEFAULT_STT_MODEL);
        assert_eq!(voice.limits.per_user, 7);
        assert_eq!(voice.limits.total, DEFAULT_VOICE_DAILY_LIMIT);
    }

    #[test]
    fn a_mistyped_spend_cap_refuses_the_boot() {
        for bad in ["0", "-1", "3o", "1.5"] {
            let message = resolve(RawSettings {
                daily_limit: Some(bad),
                ..complete()
            })
            .expect_err(bad);
            assert!(message.contains("PRINT_ASSISTANT_DAILY_LIMIT"), "{message}");
            let message = resolve(RawSettings {
                voice_daily_limit: Some(bad),
                ..complete()
            })
            .expect_err(bad);
            assert!(message.contains("PRINT_ASSISTANT_VOICE_DAILY_LIMIT"));
        }
    }

    #[test]
    fn debug_redacts_both_keys() {
        let config = resolve(complete()).unwrap();
        let debug = format!("{config:?}");
        assert!(!debug.contains("secret"), "{debug}");
        assert!(debug.contains("[redacted]") && debug.contains("test-model"));
    }
}
