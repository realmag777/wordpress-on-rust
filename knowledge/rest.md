# REST routes

There are no REST routes by default (constitution 23). Each route below was made for a specific task.

| Method | Path | Plugin | Capability | Rate/min | Description |
|---|---|---|---|---|---|
| GET | `/api/my-orders/{id}` | my-orders | read | 60 | One order of the current customer. |
| POST | `/api/my-orders` | my-orders | read | 20 | Places a quick order for one product. |
| GET | `/api/my-orders` | my-orders | read | 60 | The latest orders of the current customer. |

