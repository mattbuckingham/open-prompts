//! Model facts: context windows and prices from `docs/PROVIDERS.md`.
//! Parsed into config tables and merged key by key; never fetches prices or performs I/O.

use std::collections::BTreeMap;

use super::ConfigError;

/// US dollars per million tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Prices {
    pub input: Option<f64>,
    pub output: Option<f64>,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    pub cache_write_1h: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LongPrompt {
    /// Prompt tokens strictly above this use the long-prompt prices.
    pub over: u64,
    pub prices: Prices,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelInfo {
    pub context_window: Option<u64>,
    pub prices: Prices,
    pub long_prompt: Option<LongPrompt>,
}

fn prices(
    input: f64,
    output: f64,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
    cache_write_1h: Option<f64>,
) -> Prices {
    Prices {
        input: Some(input),
        output: Some(output),
        cache_read,
        cache_write,
        cache_write_1h,
    }
}

pub(super) fn builtin_models() -> BTreeMap<String, ModelInfo> {
    let mut models = BTreeMap::new();

    models.insert(
        "anthropic:claude-opus-5-5".to_string(),
        ModelInfo {
            context_window: Some(1_000_000),
            prices: prices(4.0, 20.0, Some(0.20), Some(5.0), Some(8.0)),
            long_prompt: None,
        },
    );
    models.insert(
        "anthropic:claude-sonnet-5-5".to_string(),
        ModelInfo {
            context_window: Some(1_000_000),
            prices: prices(2.0, 10.0, Some(0.10), Some(2.50), Some(4.0)),
            long_prompt: None,
        },
    );
    models.insert(
        "anthropic:claude-haiku-5-5".to_string(),
        ModelInfo {
            context_window: None,
            prices: prices(0.10, 0.50, Some(0.01), Some(0.125), Some(0.20)),
            long_prompt: Some(LongPrompt {
                over: 100_000,
                prices: prices(0.50, 2.50, Some(0.05), Some(0.625), Some(1.0)),
            }),
        },
    );
    models.insert(
        "anthropic:claude-fable-5-2".to_string(),
        ModelInfo {
            context_window: Some(1_000_000),
            prices: prices(8.0, 40.0, Some(0.20), Some(10.0), Some(16.0)),
            long_prompt: None,
        },
    );
    models.insert(
        "openai:gpt-6.2-sol".to_string(),
        ModelInfo {
            context_window: None,
            prices: prices(2.0, 10.0, Some(0.10), None, None),
            long_prompt: None,
        },
    );
    models.insert(
        "openai:gpt-6-luna".to_string(),
        ModelInfo {
            context_window: None,
            prices: prices(0.10, 0.50, Some(0.01), None, None),
            long_prompt: None,
        },
    );
    models.insert("openai:gpt-6.2-astra".to_string(), ModelInfo::default());
    models.insert(
        "gemini:gemini-3.8-flash".to_string(),
        ModelInfo {
            context_window: None,
            prices: prices(1.50, 7.50, Some(0.15), None, None),
            long_prompt: None,
        },
    );
    models.insert(
        "gemini:gemini-3.5-flash-lite".to_string(),
        ModelInfo {
            context_window: None,
            prices: prices(0.30, 2.50, None, None, None),
            long_prompt: None,
        },
    );
    models.insert(
        "gemini:gemini-3.1-pro-preview".to_string(),
        ModelInfo {
            context_window: None,
            prices: prices(2.0, 12.0, Some(0.20), None, None),
            long_prompt: Some(LongPrompt {
                over: 200_000,
                prices: prices(4.0, 18.0, Some(0.40), None, None),
            }),
        },
    );
    models.insert("gemini:gemini-4-argon".to_string(), ModelInfo::default());
    models.insert(
        "deepseek:deepseek-flash".to_string(),
        ModelInfo {
            context_window: Some(1_000_000),
            prices: prices(0.30, 1.20, Some(0.006), None, None),
            long_prompt: None,
        },
    );
    models.insert(
        "deepseek:deepseek-v4-pro".to_string(),
        ModelInfo {
            context_window: Some(1_000_000),
            prices: prices(1.32, 3.96, Some(0.044), None, None),
            long_prompt: None,
        },
    );

    models
}

pub(super) fn model_from(
    name: &str,
    fields: &toml::Table,
    builtin: Option<&ModelInfo>,
) -> Result<ModelInfo, ConfigError> {
    let mut model = builtin.cloned().unwrap_or_default();
    let context = format!("model `{name}`");
    let mut long_prompt_written = false;

    for (field, value) in fields {
        match field.as_str() {
            "context_window" => {
                model.context_window = Some(integer_field(&context, field, value)?);
            }
            "input" => model.prices.input = Some(price_field(&context, field, value)?),
            "output" => model.prices.output = Some(price_field(&context, field, value)?),
            "cache_read" => {
                model.prices.cache_read = Some(price_field(&context, field, value)?);
            }
            "cache_write" => {
                model.prices.cache_write = Some(price_field(&context, field, value)?);
            }
            "cache_write_1h" => {
                model.prices.cache_write_1h = Some(price_field(&context, field, value)?);
            }
            "long_prompt" => {
                let table = value.as_table().ok_or_else(|| {
                    invalid(&context, field, "must be a table of prices and `over`")
                })?;
                let mut long = model.long_prompt.take().unwrap_or(LongPrompt {
                    over: 0,
                    prices: Prices::default(),
                });
                let long_context = format!("{context}.long_prompt");
                for (key, item) in table {
                    match key.as_str() {
                        "over" => long.over = integer_field(&long_context, key, item)?,
                        "input" => {
                            long.prices.input = Some(price_field(&long_context, key, item)?);
                        }
                        "output" => {
                            long.prices.output = Some(price_field(&long_context, key, item)?);
                        }
                        "cache_read" => {
                            long.prices.cache_read = Some(price_field(&long_context, key, item)?);
                        }
                        "cache_write" => {
                            long.prices.cache_write = Some(price_field(&long_context, key, item)?);
                        }
                        "cache_write_1h" => {
                            long.prices.cache_write_1h =
                                Some(price_field(&long_context, key, item)?);
                        }
                        other => return Err(unknown_field(&long_context, other)),
                    }
                }
                model.long_prompt = Some(long);
                long_prompt_written = true;
            }
            other => return Err(unknown_field(&context, other)),
        }
    }

    if long_prompt_written
        && model
            .long_prompt
            .as_ref()
            .is_some_and(|long| long.over == 0)
        && !fields
            .get("long_prompt")
            .and_then(toml::Value::as_table)
            .is_some_and(|table| table.contains_key("over"))
        && builtin.and_then(|info| info.long_prompt.as_ref()).is_none()
    {
        return Err(invalid(&context, "long_prompt", "needs `over`"));
    }

    Ok(model)
}

fn invalid(context: &str, field: &str, problem: &str) -> ConfigError {
    ConfigError::InvalidField {
        context: format!("{context}, field `{field}`"),
        problem: problem.to_string(),
    }
}

fn unknown_field(context: &str, field: &str) -> ConfigError {
    ConfigError::InvalidField {
        context: context.to_string(),
        problem: format!("unknown field `{field}`"),
    }
}

fn integer_field(context: &str, field: &str, value: &toml::Value) -> Result<u64, ConfigError> {
    let number = value.as_integer().ok_or_else(|| {
        invalid(
            context,
            field,
            "must be a non-negative integer (a TOML integer, not a string or float)",
        )
    })?;
    u64::try_from(number).map_err(|_| invalid(context, field, "must be a non-negative integer"))
}

fn price_field(context: &str, field: &str, value: &toml::Value) -> Result<f64, ConfigError> {
    let number = match value {
        toml::Value::Float(number) => *number,
        toml::Value::Integer(number) => *number as f64,
        _ => return Err(invalid(context, field, "must be a number")),
    };
    if !number.is_finite() || number < 0.0 {
        return Err(invalid(context, field, "must be a non-negative number"));
    }
    Ok(number)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::config::{Config, ConfigError};

    use super::*;

    #[test]
    fn builtin_prices_match_the_providers_doc() {
        let models = builtin_models();
        let opus = &models["anthropic:claude-opus-5-5"];
        assert_eq!(opus.context_window, Some(1_000_000));
        assert_eq!(opus.prices.input, Some(4.0));
        assert_eq!(opus.prices.output, Some(20.0));
        assert_eq!(opus.prices.cache_read, Some(0.20));
        assert_eq!(opus.prices.cache_write, Some(5.0));
        assert_eq!(opus.prices.cache_write_1h, Some(8.0));

        let haiku = &models["anthropic:claude-haiku-5-5"];
        assert_eq!(haiku.context_window, None);
        let long = haiku
            .long_prompt
            .as_ref()
            .unwrap_or_else(|| panic!("haiku needs long-prompt prices"));
        assert_eq!(long.over, 100_000);
        assert_eq!(long.prices.input, Some(0.50));
        assert_eq!(long.prices.output, Some(2.50));

        let astra = &models["openai:gpt-6.2-astra"];
        assert_eq!(astra, &ModelInfo::default());
    }

    #[test]
    fn a_user_model_table_merges_one_price_at_a_time() {
        let text = r#"
[models."anthropic:claude-opus-5-5"]
input = 3.5

[models."anthropic:claude-haiku-5-5".long_prompt]
output = 3
"#;
        let config = Config::from_toml(text, Path::new("/cfg"))
            .unwrap_or_else(|error| panic!("config should parse: {error}"));
        let opus = &config.models["anthropic:claude-opus-5-5"];
        assert_eq!(opus.prices.input, Some(3.5));
        assert_eq!(opus.prices.output, Some(20.0));
        assert_eq!(opus.context_window, Some(1_000_000));

        let haiku = &config.models["anthropic:claude-haiku-5-5"];
        let long = haiku
            .long_prompt
            .as_ref()
            .unwrap_or_else(|| panic!("haiku long prompt should remain"));
        assert_eq!(long.over, 100_000);
        assert_eq!(long.prices.input, Some(0.50));
        assert_eq!(long.prices.output, Some(3.0));
    }

    #[test]
    fn an_unknown_model_key_names_the_table() {
        let error = Config::from_toml(
            "[models.\"anthropic:claude-opus-5-5\"]\nprice = 1\n",
            Path::new("/cfg"),
        )
        .err()
        .unwrap_or_else(|| panic!("unknown key should be rejected"));
        match &error {
            ConfigError::InvalidField { context, problem } => {
                assert!(context.contains("anthropic:claude-opus-5-5"), "{context}");
                assert!(problem.contains("unknown field `price`"), "{problem}");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn a_new_long_prompt_table_needs_over() {
        let error = Config::from_toml(
            "[models.\"openai:gpt-6.2-sol\".long_prompt]\ninput = 4\n",
            Path::new("/cfg"),
        )
        .err()
        .unwrap_or_else(|| panic!("long_prompt without over should fail"));
        assert!(error.to_string().contains("over"), "error: {error}");
    }

    #[test]
    fn price_values_must_be_numbers() {
        let error = Config::from_toml(
            "[models.\"openai:gpt-6.2-sol\"]\ninput = \"4\"\n",
            Path::new("/cfg"),
        )
        .err()
        .unwrap_or_else(|| panic!("a string price should fail"));
        assert!(error.to_string().contains("input"), "error: {error}");
    }
}
