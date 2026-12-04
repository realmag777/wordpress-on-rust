# my-orders (test plugin)

Third-party style plugin used to test the review pipeline. Version 0.1.0 contains two deliberate
stage 2 vulnerabilities:

1. `GET /api/my-orders/{id}` returns any order to any logged-in user (IDOR, CWE-639).
2. `POST /api/my-orders` takes the price from the buyer (CWE-602, client-side enforcement).

Version 0.2.0 adds `GET /api/my-orders` (the customer’s latest orders); the two holes of 0.1.0 are still there.
