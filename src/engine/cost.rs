//! Estimates one reply's cost from its token counts and model prices.
//! Pure arithmetic; never fetches prices or changes stored data.

use crate::config::ModelInfo;
use crate::providers::Usage;

/// US dollars, or `None` when the model has no input or output price.
/// Missing cache prices fall back to the resolved input price; a prompt over
/// `long_prompt.over` uses long-prompt prices, with missing keys falling back
/// to the normal ones (PROVIDERS.md § Usage and cost).
pub fn cost(usage: &Usage, model: &ModelInfo) -> Option<f64> {
    let input_tokens = usage.input_tokens?;
    let output_tokens = usage.output_tokens.unwrap_or(0);
    let normal = model.prices;
    let long = model
        .long_prompt
        .as_ref()
        .filter(|long| input_tokens > long.over)
        .map(|long| long.prices);
    let price = |normal: Option<f64>, long: Option<f64>| -> Option<f64> { long.or(normal) };

    let input_price = price(normal.input, long.and_then(|p| p.input))?;
    let output_price = price(normal.output, long.and_then(|p| p.output))?;
    let cache_read_price =
        price(normal.cache_read, long.and_then(|p| p.cache_read)).unwrap_or(input_price);
    let cache_write_price =
        price(normal.cache_write, long.and_then(|p| p.cache_write)).unwrap_or(input_price);
    let cache_write_1h_price =
        price(normal.cache_write_1h, long.and_then(|p| p.cache_write_1h)).unwrap_or(input_price);

    let cached = usage.cached_tokens.unwrap_or(0).min(input_tokens);
    let remaining = input_tokens - cached;
    let writes_1h = usage.cache_write_1h_tokens.unwrap_or(0).min(remaining);
    let remaining = remaining - writes_1h;
    let writes_5m = usage.cache_write_tokens.unwrap_or(0).min(remaining);
    let uncached = remaining - writes_5m;

    let dollars = uncached as f64 * input_price
        + cached as f64 * cache_read_price
        + writes_5m as f64 * cache_write_price
        + writes_1h as f64 * cache_write_1h_price
        + output_tokens as f64 * output_price;
    Some(dollars / 1_000_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{LongPrompt, Prices};

    fn usage(input: u64, cached: u64, writes_5m: u64, writes_1h: u64, output: u64) -> Usage {
        Usage {
            input_tokens: Some(input),
            cached_tokens: Some(cached),
            cache_write_tokens: Some(writes_5m),
            cache_write_1h_tokens: Some(writes_1h),
            output_tokens: Some(output),
            reasoning_tokens: None,
        }
    }

    fn prices(input: f64, output: f64) -> Prices {
        Prices {
            input: Some(input),
            output: Some(output),
            cache_read: None,
            cache_write: None,
            cache_write_1h: None,
        }
    }

    fn model(prices: Prices) -> ModelInfo {
        ModelInfo {
            context_window: None,
            prices,
            long_prompt: None,
        }
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "actual {actual}, expected {expected}"
        );
    }

    #[test]
    fn a_reply_charges_cached_reads_and_both_cache_writes() {
        let mut p = prices(4.0, 20.0);
        p.cache_read = Some(0.20);
        p.cache_write = Some(5.0);
        p.cache_write_1h = Some(8.0);
        let reply = usage(10_000, 4_000, 2_000, 1_000, 3_000);
        let cost = cost(&reply, &model(p)).unwrap_or_else(|| panic!("priced model needs a cost"));
        let expected =
            (3_000.0 * 4.0 + 4_000.0 * 0.20 + 2_000.0 * 5.0 + 1_000.0 * 8.0 + 3_000.0 * 20.0)
                / 1_000_000.0;
        assert_close(cost, expected);
    }

    #[test]
    fn a_missing_cache_price_falls_back_to_input() {
        let reply = usage(1_000, 400, 100, 100, 0);
        let cost = cost(&reply, &model(prices(4.0, 20.0))).unwrap_or_else(|| panic!("cost"));
        assert_close(cost, 1_000.0 * 4.0 / 1_000_000.0);
    }

    #[test]
    fn a_prompt_over_the_long_limit_uses_long_prices() {
        let p = Prices {
            input: Some(0.10),
            output: Some(0.50),
            cache_read: Some(0.01),
            cache_write: Some(0.125),
            cache_write_1h: Some(0.20),
        };
        let info = ModelInfo {
            context_window: None,
            prices: p,
            long_prompt: Some(LongPrompt {
                over: 100_000,
                prices: Prices {
                    input: Some(0.50),
                    output: Some(2.50),
                    cache_read: Some(0.05),
                    cache_write: Some(0.625),
                    cache_write_1h: Some(1.0),
                },
            }),
        };
        let at_limit =
            cost(&usage(100_000, 0, 0, 0, 1_000), &info).unwrap_or_else(|| panic!("cost"));
        assert_close(at_limit, (100_000.0 * 0.10 + 1_000.0 * 0.50) / 1_000_000.0);
        let over = cost(&usage(100_001, 0, 0, 0, 1_000), &info).unwrap_or_else(|| panic!("cost"));
        assert_close(over, (100_001.0 * 0.50 + 1_000.0 * 2.50) / 1_000_000.0);
    }

    #[test]
    fn long_prices_fall_back_to_normal_prices_key_by_key() {
        let p = Prices {
            input: Some(1.0),
            output: Some(2.0),
            cache_read: Some(3.0),
            cache_write: None,
            cache_write_1h: None,
        };
        let info = ModelInfo {
            context_window: None,
            prices: p,
            long_prompt: Some(LongPrompt {
                over: 10,
                prices: Prices {
                    input: Some(5.0),
                    output: None,
                    cache_read: None,
                    cache_write: None,
                    cache_write_1h: None,
                },
            }),
        };
        let cost = cost(&usage(20, 10, 0, 0, 0), &info).unwrap_or_else(|| panic!("cost"));
        // input from long (5), cached price from normal (3), output from normal (2).
        assert_close(cost, (10.0 * 5.0 + 10.0 * 3.0) / 1_000_000.0);
    }

    #[test]
    fn a_model_without_input_or_output_price_has_no_cost() {
        let reply = usage(1_000, 0, 0, 0, 10);
        assert_eq!(cost(&reply, &ModelInfo::default()), None);
        let mut p = prices(1.0, 2.0);
        p.output = None;
        assert_eq!(cost(&reply, &model(p)), None);
        assert_eq!(cost(&Usage::default(), &model(prices(1.0, 2.0))), None);
    }
}

#[cfg(test)]
mod builtin_tests {
    use super::*;
    use crate::config::Config;
    use crate::providers::Usage;

    #[test]
    fn builtin_haiku_over_100k_uses_the_long_prompt_prices() {
        let config = Config::with_defaults(std::path::Path::new("/nonexistent"));
        let haiku = &config.models["anthropic:claude-haiku-5-5"];
        let reply = Usage {
            input_tokens: Some(100_001),
            cached_tokens: Some(0),
            cache_write_tokens: Some(0),
            cache_write_1h_tokens: Some(0),
            output_tokens: Some(1_000),
            reasoning_tokens: None,
        };
        let cost = cost(&reply, haiku).unwrap_or_else(|| panic!("haiku is priced"));
        let expected = (100_001.0 * 0.50 + 1_000.0 * 2.50) / 1_000_000.0;
        assert!(
            (cost - expected).abs() < 1e-12,
            "actual {cost}, expected {expected}"
        );
    }
}
