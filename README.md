# Balthazar

Self-hosted personal finance: bank accounts, investments, crypto, property, debts, budget and net
worth in one web app, on one SQLite file. For a home network, never the open internet: it has had
no security audit. (The code still says Picsou, the project it comes from.)

![The dashboard, with invented figures](docs/screenshots/dashboard.png)

## Run it

```sh
git clone https://github.com/Gomerinho/balthazar.git && cd balthazar
cp docker/.env.example docker/.env      # pick the bank connectors here: COMPOSE_PROFILES
docker compose -f docker/docker-compose.yml up -d --build
```

Open <http://localhost:8080>: the setup wizard does the rest. Enable Banking refuses plain HTTP, so
set HTTPS up *before* the wizard if you use it. That, updates and backups:
[docs/deployment.md](docs/deployment.md).

## Work on it

Needs Rust stable, Node, Python 3, GNU Make and [uv](https://docs.astral.sh/uv/) (`make check` type checks the Python sidecars with it). Bun is used when installed, fetched by `npx` if not.

```sh
make dev-data   # once, before the first `make dev`: a database filled with invented data
make dev        # backend on :8080, Vite on :5173, or the next free ports
make check      # every check there is
make fix        # format, safe lint fixes
make deploy     # put the commit live on this machine
```

`make dev-data` creates two members who must never see each other's data, `alice` (admin) and `bob`, both with
the password `balthazar-dev`. It only ever writes to this checkout's `backend-rs/.local`, and refuses when a
database is already there: delete that folder to start over. Shares get their price once `make dev` is online.

`make dev` can run in several worktrees at once: each takes the next free pair of ports (8081 and 5174, and so on)
and Vite prints the address to open. Open that one, such as `https://balthazar-5174.localhost:5174`, not
`localhost:5174`: browsers share the cookies of `localhost` between all its ports, so signing in to one app there
signs you out of the others. `SERVER_PORT`, `PORT` and `VITE_API_TARGET` choose the ports yourself. Enable
Banking only sends you back to `https://localhost:5173`: link such a bank from the worktree that has that port.

| Part | Made of |
|---|---|
| `backend-rs/` | Rust: Axum, Tokio, SQLite. Serves the API and the built frontend |
| `frontend/` | TypeScript: React, Vite, TanStack Query, Astryx |
| `services/` | Python: the banks that need a real browser to sign in, one container each |

[Architecture](docs/ARCHITECTURE.md) · [Technical choices](docs/CHOIX-TECHNIQUES.md) ·
[Security](SECURITY.md) · [License](LICENSE) (Apache 2.0 + Commons Clause)
