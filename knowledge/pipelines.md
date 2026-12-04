# Pipelines

The core runs its own handler of each stage first, then plugins in load order.

## `content_save`

| Stage | Handlers |
|---|---|
| validate | core |
| sanitize | core |
| store | core |
| after_store | core |

## `price`

| Stage | Handlers |
|---|---|
| base | core → shop |
| rules | core |
| currency_conversion | core → currency-switcher |
| rounding | core → currency-switcher |
| tax | core → shop |
| display | core |

## `request`

| Stage | Handlers |
|---|---|
| auth | core |
| route | core → page-cache |
| handler | core |
| render | core → page-cache |

