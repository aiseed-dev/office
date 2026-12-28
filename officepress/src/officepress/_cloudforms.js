// Receives the contact forms of a site of one person, on Cloudflare Pages (`_cloudforms.py`).
// It does what `_inquiries.Receiver.take` does on a server, with the same checks and the same
// answers (`_forms.read_sent`, `validate`, `render`): tests/test_site_cloudforms.py compares the two.
// A form that is accepted is a row in the D1 database. The app on the PC of the writer takes the
// rows away with the API of Cloudflare: there is no address here that gives them out.

const SITE = /*SITE*/ {};

const TEXTS = ["text", "email", "url", "tel"];
const CHOICES = ["select", "checkbox", "radio"];
const EMAIL = /^[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]+@[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?)+$/;

const escapeHtml = (s) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#x27;" })[c]);

function readSent(form, sent) {
  const out = new Map();
  for (const t of form.tags) {
    if (!t.name) continue;
    const got = sent.getAll(t.name).map((v) => v.replace(/[\p{Cc}\p{Cs}]/gu, (c) => ("\n\r\t".includes(c) ? c : "")));
    if (CHOICES.includes(t.type)) {
      const old = out.get(t.name) ?? [];
      out.set(t.name, [...new Set([...(Array.isArray(old) ? old : [old]), ...got.filter((v) => v.trim())])]);
      continue;
    }
    let v = got[0] ?? "";
    if (t.type === "acceptance") v = v.trim() ? "1" : "";
    else if (t.type === "hidden") v = t.values[0] ?? ""; // the visitor cannot change it
    else if (t.type === "textarea") v = v.replace(/\r\n?/g, "\n").trim();
    else v = v.split(/\r\n|[\n\r\u2028\u2029]/).join(" ").trim();
    if (["email", "tel", "number", "range", "date"].includes(t.type) && /[^\x00-\x7f]/.test(v)) {
      // people type ０９０－… with a Japanese input method; ー ― − are typed for a hyphen
      v = v.normalize("NFKC").replace(/[\u2010-\u2015\u2212\u30fc]/g, "-");
    }
    out.set(t.name, v);
  }
  return out;
}

function isDate(v) {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(v);
  if (!m || m[1] === "0000") return false;
  const d = new Date(`${v}T00:00:00Z`);
  return !Number.isNaN(d.getTime()) && d.toISOString().slice(0, 10) === v;
}

function isTel(v) {
  v = v.replace(/[#*].*$/s, "").replace(/[()/.\s-]+/g, "");
  if (/^(\+|00)/.test(v)) v = "+" + v.replace(/^[+0]+/, "");
  return /^\+?[0-9]+$/.test(v) && v.length > 5 && v.length < 16;
}

const isUrl = (v) => /^(?:(?:https?|ftps?|mailto|tel):\/\/?\S+|(?:mailto|tel):\S+)$/i.test(v);
const isNumber = (v) => /^-?(?:[0-9]+|[0-9]*\.[0-9]+)(?:[eE][+-]?[0-9]+)?$/.test(v);

function checkText(t, v) {
  if (t.type === "email" && (v.length > 2000 || !EMAIL.test(v))) return "invalid_email";
  if (t.type === "url" && !isUrl(v)) return "invalid_url";
  if (t.type === "tel" && !isTel(v)) return "invalid_tel";
  if (TEXTS.includes(t.type) || t.type === "textarea") {
    return v.length > t.most ? "invalid_too_long" : t.least && v.length < t.least ? "invalid_too_short" : "";
  }
  if (t.type === "date") {
    return !isDate(v) ? "invalid_date" : t.low && v < t.low ? "date_too_early" : t.high && v > t.high ? "date_too_late" : "";
  }
  if (!isNumber(v) || v.length > 100) return "invalid_number";
  return t.low && Number(v) < Number(t.low) ? "number_too_small" : t.high && Number(v) > Number(t.high) ? "number_too_large" : "";
}

function validate(form, given) {
  const errors = new Map();
  for (const t of form.tags) {
    if (!t.name || errors.has(t.name) || t.type === "hidden") continue;
    const v = given.get(t.name) ?? "";
    let code = "";
    if (t.type === "acceptance") {
      if (!t.optional && Boolean(v) === t.invert) code = "accept_terms";
    } else if (!v.length) {
      code = t.required ? "invalid_required" : "";
    } else if (CHOICES.includes(t.type)) {
      if ([...v].some((x) => !t.allowed.includes(x))) code = "invalid_choice";
      else if (v.length > 1 && !t.many) code = "too_many_choices";
    } else {
      code = checkText(t, v);
    }
    if (code) errors.set(t.name, code);
  }
  return errors;
}

// The form with what was typed, the words for each field that is wrong, and the words under it.
function render(form, page, given, errors, said) {
  const field = (t) => {
    const v = given.get(t.name) ?? "";
    const error = errors.has(t.name) ? form.messages[errors.get(t.name)] : "";
    const on = (i) => (t.type === "acceptance" ? Boolean(v) : (Array.isArray(v) ? v : [v]).includes(t.shown[i]));
    return (error ? t.bad : t.ok).replace(/ \ue004(\w+):(\d+)\ue005|\ue002|\ue003/g, (m, word, i) =>
      word ? (on(Number(i)) ? " " + word : "") : m === "\ue002" ? escapeHtml(typeof v === "string" ? v : "") : escapeHtml(error));
  };
  return form.html.replace(/\ue000(\d+)\ue001|\ue006|\ue007/g, (m, i) =>
    i !== undefined ? field(form.tags[Number(i)]) : escapeHtml(m === "\ue006" ? page : said));
}

// The address that Cloudflare Pages has for a file: a.html is at /a, and index.html at its folder.
function addressOf(page) {
  return "/" + page.replace(/(^|\/)index\.html$/, "$1").replace(/\.html$/, "").split("/").map(encodeURIComponent).join("/");
}

function answer(status, text, headers = {}) {
  return new Response(text, { status, headers: { "Content-Type": "text/plain; charset=utf-8", "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff", ...headers } });
}

// True if too many forms came: from one address, in all, or more than the app has taken away.
async function tooMany(db, ip, now) {
  const [[one], [all], [kept]] = (await db.batch([
    db.prepare("SELECT count(*) AS n FROM inbox WHERE at > ? AND ip = ?").bind(now - SITE.perAddress[1] * 1000, ip),
    db.prepare("SELECT count(*) AS n FROM inbox WHERE at > ?").bind(now - SITE.perSite[1] * 1000),
    db.prepare("SELECT count(*) AS n FROM inbox"),
  ])).map((r) => r.results);
  return one.n >= SITE.perAddress[0] || all.n >= SITE.perSite[0] || kept.n >= SITE.most;
}

async function take(request, env) {
  if (!(request.headers.get("Content-Type") ?? "").toLowerCase().startsWith("application/x-www-form-urlencoded")) {
    return answer(415, "この形では受け取れません。\n");
  }
  if (Number(request.headers.get("Content-Length") ?? 0) > SITE.maxBody) return answer(413, "送られた内容が大きすぎます。\n");
  const body = await request.arrayBuffer();
  if (body.byteLength > SITE.maxBody) return answer(413, "送られた内容が大きすぎます。\n");
  const sent = new URLSearchParams(new TextDecoder().decode(body));
  if ([...sent.keys()].length > 300) return answer(400, "この形では受け取れません。\n");

  const id = sent.get("_form") ?? "";
  const page = sent.get("_page") ?? "";
  const form = Object.hasOwn(SITE.forms, id) ? SITE.forms[id] : null;
  if (!form || !form.pages.includes(page)) return answer(404, "このフォームは、いまは使えません。\n");
  const address = new URL(request.url).origin + addressOf(page);
  const given = readSent(form, sent);
  const errors = validate(form, given);

  const again = async (said) => {
    const got = await env.ASSETS.fetch(new Request(address));
    const html = got.ok ? await got.text() : "";
    const start = html.indexOf(`<!--officepress-form ${id}-->`);
    const last = "<!--/officepress-form-->";
    const end = html.indexOf(last, start);
    if (start < 0 || end < 0) return answer(200, form.messages[said] + "\n");
    const text = html.slice(0, start) + render(form, page, given, errors, form.messages[said]) + html.slice(end + last.length);
    // the links of the page are written from its own address
    const base = `<base href="${escapeHtml(address)}">`;
    return answer(200, text.replace(/<head\b[^>]*>/i, (m) => m + base), { "Content-Type": "text/html; charset=utf-8" });
  };
  if (errors.size) return again([...errors.values()].every((c) => c === "accept_terms") ? "accept_terms" : "validation_error");

  const db = env[SITE.binding];
  const now = Date.now();
  const ip = request.headers.get("CF-Connecting-IP") ?? "";
  const trapped = Boolean((sent.get(SITE.trap) ?? "").trim());
  try {
    if (await tooMany(db, ip, now)) return await again("mail_sent_ng");
    const kinds = new Map(form.tags.map((t) => [t.name, t.type]));
    const data = {
      form: form.title, form_id: id, page, url: address, trapped, agent: (request.headers.get("User-Agent") ?? "").slice(0, 300),
      fields: [...given].map(([name, v]) => [name, kinds.get(name), v]),
    };
    const key = [...crypto.getRandomValues(new Uint8Array(4))].map((b) => b.toString(16).padStart(2, "0")).join("");
    await db.prepare("INSERT INTO inbox (key, at, ip, data) VALUES (?, ?, ?, ?)").bind(key, now, ip, JSON.stringify(data)).run();
  } catch (e) {
    console.error("officepress: the form was not kept", e?.name); // not what the visitor wrote
    return again("mail_sent_ng");
  }
  return trapped ? again("spam") : answer(303, "", { Location: `${address}#wpcf7-${id}-sent` });
}

export default {
  async fetch(request, env) {
    if (new URL(request.url).pathname !== SITE.path) return env.ASSETS.fetch(request);
    return request.method === "POST" ? take(request, env) : answer(405, "", { Allow: "POST" });
  },
};
