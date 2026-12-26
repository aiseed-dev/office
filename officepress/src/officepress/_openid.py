"""Asks Google or Apple for the address of a visitor's account (OpenID Connect, authorization code).

The server talks to them only after a visitor has pressed their button, and only if the
administrator has written `~/.config/officepress/外部のID.toml` on the server. Nothing of the account
is kept but whether its address is the one in the form, or the one of a member (`_members`).

The ID token is taken straight from the token endpoint over HTTPS, so its signature is not checked
again (OpenID Connect Core 3.1.3.7).
"""

from __future__ import annotations

import base64
import json
import os
import re
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from urllib.parse import urlencode

from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError


@dataclass(frozen=True)
class Way:
    title: str
    ask: str            # the page of the provider for the visitor
    token: str          # where the server changes the code into an ID token
    issuers: tuple
    keys: tuple         # what the settings must have


WAYS = {
    "google": Way("Google", "https://accounts.google.com/o/oauth2/v2/auth", "https://oauth2.googleapis.com/token",
                  ("https://accounts.google.com", "accounts.google.com"), ("クライアントID", "シークレット")),
    "apple": Way("Apple", "https://appleid.apple.com/auth/authorize", "https://appleid.apple.com/auth/token",
                 ("https://appleid.apple.com",), ("サービスID", "チームID", "キーID", "キーのファイル")),
}


class NotConfirmed(Exception):
    """The account does not confirm the address: words for the visitor."""


def settings_file() -> str:
    return os.path.join(os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config"), "officepress", "外部のID.toml")


def settings() -> dict:
    """{"google": {...}, "apple": {...}}: the providers whose settings are complete on this machine."""
    path = settings_file()
    if not os.path.isfile(path):
        return {}
    try:
        raw = _site._read_toml(path)
    except (ValueError, OSError) as e:
        raise SiteError(f"{path}: {e}")
    out = {}
    for id, w in WAYS.items():
        got = raw.get(w.title)
        got = {k: str(got.get(k) or "").strip() for k in w.keys} if isinstance(got, dict) else {}
        if got and all(got.values()):
            out[id] = got
    private = [path] + [os.path.expanduser(c["キーのファイル"]) for c in out.values() if "キーのファイル" in c]
    for p in private:
        if not os.path.isfile(p):
            raise SiteError(f"{p}: ファイルがありません")
        if os.name != "nt" and os.stat(p).st_mode & 0o077:
            raise SiteError(f"{p}: ほかの人が読めます。chmod 600 で、本人だけが読めるようにしてください")
    return out


def _client(c: dict) -> str:
    return c.get("クライアントID") or c.get("サービスID") or ""


def ask_address(way: str, back: str, state: str, nonce: str) -> str:
    """The address of the provider's page. It sends the visitor back to `back`."""
    q = {"client_id": _client(settings()[way]), "redirect_uri": back, "response_type": "code", "scope": "openid email",
         "state": state, "nonce": nonce}
    if way == "apple":
        # Apple gives the address only with a form that its page posts back
        q.update(scope="email", response_mode="form_post")
    return WAYS[way].ask + "?" + urlencode(q)


def _b64(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def _raw_signature(der: bytes) -> bytes:
    """An ECDSA signature of P-256 from the form of openssl (DER) into that of a JWT (r and s)."""
    numbers, i = [], 2
    for _ in range(2):
        if der[:1] != b"\x30" or der[i:i + 1] != b"\x02":
            raise SiteError("openssl の署名を読めませんでした")
        n = der[i + 1]
        numbers.append(int.from_bytes(der[i + 2:i + 2 + n], "big"))
        i += 2 + n
    if max(numbers) >= 1 << 256:
        raise SiteError("Apple のキーのファイルが、P-256 の鍵ではありません")
    return b"".join(x.to_bytes(32, "big") for x in numbers)


def apple_secret(c: dict, now: float | None = None) -> str:
    """The client secret of Apple: a JWT that the key of the developer account signs."""
    t = int(time.time() if now is None else now)
    head = {"alg": "ES256", "kid": c["キーID"]}
    body = {"iss": c["チームID"], "iat": t, "exp": t + 300, "aud": "https://appleid.apple.com", "sub": c["サービスID"]}
    text = ".".join(_b64(json.dumps(x, separators=(",", ":")).encode()) for x in (head, body))
    r = ops._run(["openssl", "dgst", "-sha256", "-sign", os.path.expanduser(c["キーのファイル"])], input=text.encode(), timeout=20)
    if r.rc != 0:
        raise SiteError("Apple のキーのファイルで署名できませんでした")
    return text + "." + _b64(_raw_signature(r.raw))


def _claims(token: str) -> dict:
    parts = token.split(".")
    if len(parts) != 3 or not re.fullmatch(r"[A-Za-z0-9_-]+", parts[1]):
        raise SiteError("ID トークンの形が正しくありません")
    got = json.loads(base64.urlsafe_b64decode(parts[1] + "=" * (-len(parts[1]) % 4)))
    if not isinstance(got, dict):
        raise SiteError("ID トークンの形が正しくありません")
    return got


def account(way: str, code: str, back: str, nonce: str) -> dict:
    """Changes the code into what the provider says of the account. Raises SiteError."""
    w, c = WAYS[way], settings()[way]
    secret = apple_secret(c) if way == "apple" else c["シークレット"]
    data = urlencode({"client_id": _client(c), "client_secret": secret, "code": code, "redirect_uri": back,
                      "grant_type": "authorization_code"}).encode()
    try:
        with urllib.request.urlopen(urllib.request.Request(w.token, data, {"Accept": "application/json"}), timeout=15) as r:
            answer = json.loads(r.read(200_000))
        claims = _claims(str(answer["id_token"]))
    except urllib.error.HTTPError as e:
        # `invalid_client`, `invalid_grant` ... : the word of the standard, not the whole answer
        m = re.search(rb'"error"\s*:\s*"([a-z_]{1,40})"', e.read(20_000))
        raise SiteError(f"{w.title}: {e.code} {m.group(1).decode() if m else ''}".strip())
    except (OSError, ValueError, KeyError, TypeError) as e:
        raise SiteError(f"{w.title}: {type(e).__name__}")
    exp = claims.get("exp")
    if claims.get("iss") not in w.issuers or claims.get("aud") != _client(c) or not isinstance(exp, (int, float)) \
            or exp < time.time() - 60 or not nonce or claims.get("nonce") != nonce:
        raise SiteError(f"{w.title}: この確認のための ID トークンではありません")
    return claims


def _yes(v) -> bool:
    return v is True or v == "true"         # both providers write it as text or as true


def vouched(way: str, claims: dict) -> str:
    """The address of the account, if the provider vouches for it. Raises `NotConfirmed`."""
    mail = str(claims.get("email") or "").strip().lower()
    # Google vouches for its own addresses only: Gmail and the domains that it hosts (`hd`)
    if not mail or not _yes(claims.get("email_verified")) or way == "google" and not (mail.endswith("@gmail.com") or claims.get("hd")):
        raise NotConfirmed(f"このアカウントのメールアドレスは、{WAYS[way].title} では確かめられません。")
    return mail


def confirm(way: str, claims: dict, address: str) -> None:
    """Raises `NotConfirmed` unless the provider vouches for `address`."""
    title = WAYS[way].title
    mail = str(claims.get("email") or "").strip().lower()
    same = bool(mail) and mail == address.strip().lower()
    if not same and way == "apple" and _yes(claims.get("is_private_email")):
        raise NotConfirmed("Apple でメールを非公開にしたので、アドレスを確かめられませんでした。届いたメールのアドレスを開いて、確認してください。")
    if not same:
        raise NotConfirmed(f"{title} のアカウントのメールアドレスが、フォームに書いたアドレスと違います。届いたメールのアドレスを開いて、確認してください。")
    try:
        vouched(way, claims)
    except NotConfirmed:
        raise NotConfirmed(f"このメールアドレスは、{title} では確かめられません。届いたメールのアドレスを開いて、確認してください。")
