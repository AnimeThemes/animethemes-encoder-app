/// Splits a filtergraph into its top-level comma-separated filters. FFmpeg
/// expressions can also contain commas inside quotes, parentheses and escapes.
pub fn split_filters(graph: &str) -> Vec<String> {
    let mut filters = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    let mut depth = 0usize;

    for (index, character) in graph.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        if let Some(active) = quote {
            if character == active {
                quote = None;
            }
            continue;
        }

        match character {
            '\'' | '"' => quote = Some(character),
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let value = graph[start..index].trim();
                if !value.is_empty() {
                    filters.push(value.to_owned());
                }
                start = index + 1;
            }
            _ => {}
        }
    }

    let value = graph[start..].trim();
    if !value.is_empty() {
        filters.push(value.to_owned());
    }
    filters
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_filter_expressions() {
        let graph = r"afade=d=0.5,volume=enable='between(t,0,1)':volume=0,volume=if(t\,1\,2)";
        assert_eq!(
            split_filters(graph),
            [
                "afade=d=0.5",
                "volume=enable='between(t,0,1)':volume=0",
                r"volume=if(t\,1\,2)"
            ]
        );
    }
}
