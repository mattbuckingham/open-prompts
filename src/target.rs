//! The `provider:model` target, split on the first colon.
//!
//! Parsing is purely syntactic. It must not check that the provider is
//! configured or that the model exists.

use std::fmt;

use thiserror::Error;

/// A provider and the model used on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The provider name, e.g. `anthropic` or `ollama`.
    pub provider: String,
    /// The model ID, which may itself contain colons (e.g. `qwen3:8b`).
    pub model: String,
}

/// Why a string is not a valid target.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TargetError {
    /// There is no colon separating the provider from the model.
    #[error("a target needs a colon, as in `provider:model`")]
    MissingColon,
    /// Nothing appears before the colon.
    #[error("the provider name before the colon is empty")]
    EmptyProvider,
    /// Nothing appears after the colon.
    #[error("the model name after the colon is empty")]
    EmptyModel,
}

impl Target {
    /// Split on the **first** colon so `ollama:qwen3:8b` keeps `qwen3:8b` whole.
    ///
    /// Whitespace around either half is trimmed, so `Display` may not reproduce
    /// the exact input string.
    pub fn parse(text: &str) -> Result<Target, TargetError> {
        let Some((provider, model)) = text.split_once(':') else {
            return Err(TargetError::MissingColon);
        };
        // Surrounding whitespace is almost always a copy/paste or shell artifact;
        // trim it now rather than send a provider or model name with spaces.
        let provider = provider.trim();
        let model = model.trim();
        if provider.is_empty() {
            return Err(TargetError::EmptyProvider);
        }
        if model.is_empty() {
            return Err(TargetError::EmptyModel);
        }
        Ok(Target {
            provider: provider.to_string(),
            model: model.to_string(),
        })
    }
}

impl fmt::Display for Target {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.provider, self.model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_simple_target() {
        let target = Target::parse("anthropic:claude-opus-5-5").unwrap_or_else(|error| {
            panic!("valid target rejected: {error}");
        });
        assert_eq!(target.provider, "anthropic");
        assert_eq!(target.model, "claude-opus-5-5");
    }

    #[test]
    fn keeps_colons_in_the_model_name() {
        let target = Target::parse("ollama:qwen3:8b").unwrap_or_else(|error| {
            panic!("valid target rejected: {error}");
        });
        assert_eq!(target.provider, "ollama");
        assert_eq!(target.model, "qwen3:8b");
        assert_eq!(target.to_string(), "ollama:qwen3:8b");
    }

    #[test]
    fn trims_surrounding_whitespace() {
        let target = Target::parse(" anthropic : claude-opus-5-5 ").unwrap_or_else(|error| {
            panic!("valid target rejected: {error}");
        });
        assert_eq!(target.provider, "anthropic");
        assert_eq!(target.model, "claude-opus-5-5");
    }

    #[test]
    fn keeps_internal_spaces_verbatim() -> Result<(), TargetError> {
        let target = Target::parse("anthropic:my model")?;
        assert_eq!(target.model, "my model");
        assert_eq!(target.to_string(), "anthropic:my model");
        Ok(())
    }

    #[test]
    fn rejects_a_target_without_a_colon() {
        assert_eq!(
            Target::parse("claude-opus-5-5"),
            Err(TargetError::MissingColon)
        );
    }

    #[test]
    fn rejects_an_empty_provider_or_model() {
        assert_eq!(Target::parse(":model"), Err(TargetError::EmptyProvider));
        assert_eq!(Target::parse("anthropic:"), Err(TargetError::EmptyModel));
    }
}
