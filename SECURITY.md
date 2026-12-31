# Security Policy

One person maintains Balthazar, on their free time, and nobody has audited it. Only the current `main` branch is
fixed: there are no maintained older versions and no promised delay.

## Reporting a Vulnerability

**Never put the details in a public issue.** Open an
[issue](https://github.com/Gomerinho/balthazar/issues/new) that only says you found a vulnerability, without
what it is or where: the maintainer answers there with a private way to send the rest.

## Threat Model

Balthazar (named Picsou in the code) is **self-hosted** by one person. The trust boundary is the host. A database
made by an older version may hold several members: they share the same database, encryption key, and process.

**In scope:**

- Signing in, sessions, and access keys
- One member reading or changing the data of another
- Injection, cross-site requests, and script execution in the page
- Bank and exchange credentials leaking through the API, the logs or the database

**Out of scope:**

- A compromised host, or whoever can read the `/data` volume: it holds the database and the key that decrypts it
- Denial of service
- Side-channel attacks

## What the App Does

| Subject | Implementation |
| --- | --- |
| Sign-in | Password (bcrypt), then a JWT in `HttpOnly; SameSite=Lax` cookies. They carry `Secure` as the setup wizard recorded it, else as `SECURE_COOKIES` says (on by default). |
| Two-factor authentication | Optional TOTP (RFC 6238). A code is accepted once. Recovery codes are hashed and work once. |
| "Remember me" | Opaque token, stored hashed and replaced at each use. An old one that comes back revokes the session. |
| Password change | Raises `token_version`: every JWT already issued is refused, and remembered sessions are revoked. |
| Session renewal | `/api/auth/refresh` issues new tokens. The previous refresh token stays valid until it expires (7 days by default) or the password changes. |
| Members | Queries on a member's rows filter on the signed-in member, which the build checks. Another member's row answers 404. |
| Rate limits | Login (5 per 15 min) and 2FA codes, the setup wizard, bank sign-ins, syncs, exports, password change, and access key creation. By IP address or by account. |
| Cross-origin requests | None allowed until an origin is listed, by the wizard or `ALLOWED_ORIGINS`. Wildcards are refused in the wizard and ignored in the variable. |
| Cross-site requests | A request that changes something with a session cookie is refused when `Sec-Fetch-Site`, or else `Origin` or `Referer`, says it comes from another site that is not a listed origin. |
| SQL | Values are bound parameters. |
| Page | React escapes text. Every response carries a Content-Security-Policy and refuses framing. |
| HTTP caches | API responses say `no-store` unless a route sets its own policy, as logos do. |
| Data export | The full export and the archive ask again for the password, or for the 2FA code when it is on. The spreadsheet of accounts does not. |
| Setup | `setup_audit` records the account creation, the security settings, the integrations enabled, an archive import, and the end of the setup, with the date and IP address. |

## What Is Encrypted, and What Is Not

Encrypted in the database with AES-GCM, under `CRYPTO_ENCRYPTION_KEY` (256 bits when the app generates it, and
the app does not start without it): bank, exchange and Finary credentials, the bank sessions of the connectors,
TOTP secrets, and the API key of the AI provider.

**Not encrypted:**

- The rest of the database: accounts, balances, transactions, wallet addresses, the Enable Banking session
  identifiers, and the tokens issued to connected apps
- The Enable Banking private key: a file under `/data/keys`, which the wizard creates readable by its owner only.
  A file given through `ENABLEBANKING_PRIVATE_KEY_PATH` keeps the permissions you gave it.
- The Firefox profiles of the Revolut connector, in their own volume
- The encryption key itself, in `/data/.secrets/`, next to the database

## Logs

Usernames and IP addresses appear in the logs. With `ADMIN_RECOVERY_ENABLED=true`, so does a link that resets the
administrator's password: turn it off after use. Passwords, keys, tokens, and balances have no place there: report
any you find.

## Deployment Checklist

- [ ] Go through the setup wizard on the address you will use: it records the allowed origin and the `Secure`
      flag of the cookies.
- [ ] Leave `JWT_SECRET` and `CRYPTO_ENCRYPTION_KEY` unset: the Docker image generates them on its first start.
- [ ] Turn on 2FA in the settings, and keep the recovery codes offline.
- [ ] Put a reverse proxy with TLS in front before you expose the app ([HTTPS](docs/deployment.md#https)).
- [ ] Encrypt a backup that leaves the host: the volume holds the database and its key.
- [ ] Update often: [Update](docs/deployment.md#update).
