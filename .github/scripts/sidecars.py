"""The sidecar inventory: every services/*-auth folder with a Dockerfile, and its shared base.

CI and publishing read the connector list from here, so adding a connector touches
no workflow file.

  sidecars.py                  JSON list of {"service", "base"}, one per sidecar
  sidecars.py --publish        docker.yml's build matrix: the app image, the demo frontend, then every sidecar
"""

import json
import os
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
BASE = re.compile(r"(?m)^ARG SIDECAR_BASE=picsou-sidecar-(python|chromium|camoufox)$")


def inventory():
    sidecars = []
    for dockerfile in sorted((ROOT / "services").glob("*-auth/Dockerfile")):
        match = BASE.search(dockerfile.read_text(encoding="utf-8"))
        if not match:
            sys.exit(f"{dockerfile.relative_to(ROOT)} does not name a shared base (ARG SIDECAR_BASE=picsou-sidecar-…)")
        sidecars.append({"service": dockerfile.parent.name, "base": match.group(1)})
    return sidecars


def publish_matrix(repository):
    app = {"name": "app", "image": repository, "context": ".", "dockerfile": "docker/Dockerfile", "versioned": True}
    demo = {
        "name": "demo",
        "image": f"{repository}/demo",
        "context": ".",
        "dockerfile": "docker/Dockerfile.demo",
        "versioned": True,
    }
    return [app, demo] + [
        {
            "name": sidecar["service"],
            "image": f"{repository}/{sidecar['service']}",
            "context": f"services/{sidecar['service']}",
            "dockerfile": f"services/{sidecar['service']}/Dockerfile",
            "base": sidecar["base"],
            "versioned": False,
        }
        for sidecar in inventory()
    ]


def main(args):
    if not args:
        print(json.dumps(inventory()))
    elif args == ["--publish"]:
        print(json.dumps(publish_matrix(os.environ["GITHUB_REPOSITORY"])))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
