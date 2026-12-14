"""Run on a disposable local Supabase stack with email confirmation disabled."""

import json
import os
import re
import secrets
import time
import unittest
import uuid
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import parse_qs, urlencode, urlsplit

import acceptance
from acceptance import Client


def local_port(name: str) -> int:
    match = re.fullmatch(r"http://127\.0\.0\.1:([0-9]{1,5})/?", os.getenv(name, ""))
    if not match or not 0 < int(match[1]) <= 65535:
        raise ValueError(f"Set {name} to http://127.0.0.1:<port>")
    return int(match[1])


def setUpModule() -> None:
    # Check both destinations before creating any users. Client pins connections
    # to IPv4 loopback and neither follows redirects nor uses proxy variables.
    local_port("BOARD_URL")
    local_port("BOARD_SUPABASE_URL")
    for name in ("BOARD_SUPABASE_PUBLISHABLE_KEY", "SUPABASE_SERVICE_ROLE_KEY"):
        if not re.fullmatch(r"[A-Za-z0-9_.-]+", os.getenv(name, "")):
            raise ValueError(f"Set {name} from the disposable CLI stack")
    if os.getenv("BOARD_S3_BUCKET") != "board-artifacts":
        raise ValueError("Expected BOARD_S3_BUCKET=board-artifacts")


def board(token: str) -> Client:
    return Client(local_port("BOARD_URL"), token)


def gateway(token: str = "") -> Client:
    return Client(local_port("BOARD_SUPABASE_URL"), token)


def public_headers() -> dict[str, str]:
    return {"apikey": os.environ["BOARD_SUPABASE_PUBLISHABLE_KEY"]}


def credentials() -> dict[str, str]:
    return {
        "email": f"board-{uuid.uuid4().hex}@example.com",
        "password": secrets.token_hex(20) + "Aa1!",
    }


def auth(path: str, body: dict, *, status: tuple[int, ...] = (200,)) -> dict:
    with gateway().request(
        "POST", "/auth/v1/" + path, body, headers=public_headers(), status=status
    ) as response:
        return json.load(response)


def signup() -> Client:
    return board(auth("signup", credentials())["access_token"])


class Sessions(unittest.TestCase):
    def test_github_redirect(self) -> None:
        """Follow only local hops. Simulate provider denial with real Auth state."""
        with gateway().request(
            "GET", "/auth/v1/settings", headers=public_headers()
        ) as response:
            providers = json.load(response)["external"]
        self.assertTrue(providers["github"])
        self.assertTrue(providers["email"])
        self.assertEqual(
            {key for key, enabled in providers.items() if enabled}, {"email", "github"}
        )
        path = "/auth/callback/" + uuid.uuid4().hex
        params = urlencode(
            {
                "provider": "github",
                "redirect_to": "http://127.0.0.1:3311" + path,
                "code_challenge": secrets.token_urlsafe(32),
                "code_challenge_method": "s256",
            }
        )
        with gateway().request(
            "GET", "/auth/v1/authorize?" + params, status=(302,)
        ) as response:
            destination = urlsplit(response.headers["Location"])
        self.assertEqual(
            (destination.scheme, destination.hostname), ("https", "github.com")
        )
        redirect = parse_qs(destination.query)
        self.assertEqual(redirect["client_id"], ["board-fixture"])
        self.assertEqual(
            redirect["redirect_uri"],
            [os.environ["BOARD_SUPABASE_URL"] + "/auth/v1/callback"],
        )
        denial = urlencode({"state": redirect["state"][0], "error": "access_denied"})
        with gateway().request(
            "GET", "/auth/v1/callback?" + denial, status=(302,)
        ) as response:
            callback = urlsplit(response.headers["Location"])
        self.assertEqual(
            (callback.scheme, callback.netloc, callback.path),
            ("http", "127.0.0.1:3311", path),
        )
        self.assertIn("error", parse_qs(callback.query))

    def test_login_refresh_logout(self) -> None:
        """One Auth identity keeps its workspace across independent sessions."""
        board("invalid").api("/session", {}, status=(401,))
        user = credentials()
        first = board(auth("signup", user)["access_token"])
        first.api("/channels", status=(401,))
        with ThreadPoolExecutor(max_workers=2) as pool:
            claims = [
                pool.submit(first.api, "/session", {"name": "Owner"}) for _ in range(2)
            ]
        actor, retry = (claim.result() for claim in claims)
        self.assertEqual(actor["id"], retry["id"])
        self.assertEqual(actor["workspace_id"], retry["workspace_id"])
        self.assertEqual(actor["role"], "owner")
        self.assertEqual(actor["name"], "Owner")
        first.api("/workspaces", {"name": "Lab", "owner": "Owner"}, status=(404,))

        login = "token?grant_type=password"
        auth(login, user | {"password": "wrong"}, status=(400, 401))
        session = auth(login, user)
        returning = board(session["access_token"])
        self.assertEqual(returning.api("/session", {})["id"], actor["id"])

        refresh = "token?grant_type=refresh_token"
        renewed = auth(refresh, {"refresh_token": session["refresh_token"]})
        self.assertTrue(renewed["refresh_token"] != session["refresh_token"])
        current = board(renewed["access_token"])
        visible = current.api("/channels")["actor"]
        self.assertEqual(visible["workspace_id"], actor["workspace_id"])
        self.assertEqual(visible["id"], actor["id"])

        with gateway(current.token).request(
            "POST",
            "/auth/v1/logout?scope=local",
            headers=public_headers(),
            status=(204,),
        ):
            pass
        auth(refresh, {"refresh_token": renewed["refresh_token"]}, status=(400, 401))
        current.api("/channels", status=(401,))
        first.api("/channels")


class SupabaseProjects(
    acceptance.Identity, acceptance.Research, acceptance.Files, acceptance.Collaboration
):
    """Exercise the existing REST, MCP, SSE and artifact suite with real users."""

    def setUp(self) -> None:
        self.owner = signup()
        self.workspace = self.owner.api("/session", {"name": "Owner"})["workspace_id"]
        self.other = signup()
        self.other.api("/session", {"name": "Control"})
        self.channel = self.owner.api("/channels", acceptance.PROJECT)["id"]
        self.path = f"/channels/{self.channel}"
        self.control = self.other.api(
            "/channels", acceptance.PROJECT | {"context": "Independent control"}
        )["id"]
        self.a_id, self.a = self.owner.agent(self.channel, "A")

    def join_member(self, invitation: dict) -> Client:
        member = signup()
        member.api("/session", {"invite_token": invitation["token"]})
        return member

    def test_invite_claim_and_revocation(self) -> None:
        """Only an unbound Auth identity can claim a member invitation, once."""
        invite = self.owner.api("/principals", {"role": "member", "name": "Colleague"})
        self.assertIs(self.owner.principals()[invite["id"]]["pending"], True)
        grant = {
            "role": "agent",
            "name": "Unsafe",
            "channel_id": self.channel,
            "sponsor_id": invite["id"],
        }
        self.owner.api("/principals", grant, status=(404,))
        self.owner.api(f"/principals/{invite['id']}/rotate", {}, status=(404,))
        claim = {"invite_token": invite["token"]}
        board(invite["token"]).api("/channels", status=(401,))
        self.a.api("/session", {}, status=(401,))
        self.other.api("/session", claim, status=(409,))
        member = signup()
        member.api("/session", {"invite_token": self.a.token}, status=(403,))
        actor = member.api("/session", claim)
        self.assertEqual(actor["role"], "member")
        self.assertEqual(actor["id"], invite["id"])
        self.assertEqual(actor["workspace_id"], self.workspace)
        self.assertEqual(member.api("/channels")["items"][0]["id"], self.channel)
        signup().api("/session", claim, status=(403,))
        self.owner.api(f"/principals/{invite['id']}", method="DELETE")
        member.api("/channels", status=(401,))
        member.api("/session", {}, status=(401,))

    def test_private_storage(self) -> None:
        """Prove S3 writes reached Supabase and board users cannot bypass Rust."""
        data = b"trial = 1\n"
        file_id = acceptance.reserve(self.owner, self.path, "trial.toml", data)
        with self.owner.request("PUT", f"/v1/artifacts/{file_id}/content", data):
            pass
        self.owner.api(f"/artifacts/{file_id}/finalize", {})
        key = f"board-artifacts/{self.workspace}/{self.channel}/{file_id}"
        path = f"/storage/v1/object/authenticated/{key}"
        service = os.environ["SUPABASE_SERVICE_ROLE_KEY"]
        with gateway(service).request(
            "GET", path, headers={"apikey": service}, status=(200,)
        ) as response:
            self.assertEqual(response.read(), data)
        denied = (400, 401, 403, 404)
        with gateway(self.owner.token).request(
            "GET", path, headers=public_headers(), status=denied
        ):
            pass
        with gateway().request(
            "GET",
            f"/storage/v1/object/public/{key}",
            headers=public_headers(),
            status=denied,
        ):
            pass

        cursor = self.owner.api("/channels")["items"][0]["cursor"]
        self.owner.api(
            self.path,
            {"confirm_name": acceptance.PROJECT["name"], "expected_cursor": cursor},
            method="DELETE",
        )
        for _ in range(60):
            with gateway(service).request(
                "GET", path, headers={"apikey": service}, status=(200, 400, 404)
            ) as response:
                if response.status != 200:
                    self.assertIn("not found", response.read().decode().lower())
                    break
            time.sleep(0.1)
        else:
            self.fail("Supabase still serves the deleted object")


if __name__ == "__main__":
    unittest.main(verbosity=2)
