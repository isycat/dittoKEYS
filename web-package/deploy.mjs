// Publishes a web package to a Firebase Hosting site (Hosting REST API). Needs Node.js 22, nothing else.
//   gcloud auth print-access-token | node web-package/deploy.mjs <directory> <site> [message]
// CI passes the token in ACCESS_TOKEN instead. It is never stored or logged.
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { gzipSync } from "node:zlib";

const [dir, site, message = ""] = process.argv.slice(2);
if (!dir || !/^[a-z0-9-]+$/.test(site ?? "")) {
  console.error("usage: deploy.mjs <directory> <site> [message]");
  process.exit(2);
}
const token = (process.env.ACCESS_TOKEN || readFileSync(0, "utf8")).trim();

// Only these are published: a previous build can leave a private development disk in the directory.
const required = ["index.html", "configurator.js", "configurator_bg.wasm"];
const extra = readdirSync(dir).filter((name) => name === "dittoKEYS.png" || name.endsWith("-LICENSE.txt"));
if (!extra.some((name) => name.endsWith("-LICENSE.txt"))) throw new Error(`no font licenses in ${dir}`);
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");
const files = [...required, ...extra].map((name) => {
  const content = readFileSync(join(dir, name));
  if (!content.length) throw new Error(`${name} is empty`);
  const zipped = gzipSync(content, { level: 9 });
  return { name, content, zipped, hash: sha256(zipped) };
});

async function call(method, url, body, type = "application/json") {
  const response = await fetch(url.startsWith("https:") ? url : `https://firebasehosting.googleapis.com/v1beta1/${url}`, {
    method,
    headers: { Authorization: `Bearer ${token}`, "Content-Type": type },
    body: body && (type === "application/json" ? JSON.stringify(body) : body),
    signal: AbortSignal.timeout(120_000),
  });
  const text = await response.text();
  if (!response.ok) throw new Error(`${method} ${url}: HTTP ${response.status} ${text.slice(0, 500)}`);
  return text ? JSON.parse(text) : {};
}

// The same isolation headers as the local preview server, on every path.
const isolation = {
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Embedder-Policy": "require-corp",
  "Cross-Origin-Resource-Policy": "same-origin",
  "X-Content-Type-Options": "nosniff",
};
// Search engines are to find the live site, not a preview.
const headers = { ...isolation, "Cache-Control": "no-cache", ...(site.endsWith("-preview") && { "X-Robots-Tag": "noindex" }) };
const version = await call("POST", `sites/${site}/versions`, {
  config: {
    headers: [
      { glob: "**", headers },
      { glob: "**/*.wasm", headers: { ...headers, "Content-Type": "application/wasm" } },
    ],
  },
});
const upload = await call("POST", `${version.name}:populateFiles`, {
  files: Object.fromEntries(files.map((file) => [`/${file.name}`, file.hash])),
});
for (const hash of upload.uploadRequiredHashes ?? []) {
  await call("POST", `${upload.uploadUrl}/${hash}`, files.find((file) => file.hash === hash).zipped, "application/octet-stream");
}
await call("PATCH", `${version.name}?updateMask=status`, { status: "FINALIZED" });
await call("POST", `sites/${site}/releases?versionName=${version.name}`, { message: message.slice(0, 512) });

// The site must now serve exactly what was tested.
async function verify() {
  for (const { name, content } of files) {
    const response = await fetch(`https://${site}.web.app/${name === "index.html" ? "" : name}`, {
      headers: { "Cache-Control": "no-cache" },
      signal: AbortSignal.timeout(30_000),
    });
    if (!response.ok) throw new Error(`${name}: HTTP ${response.status}`);
    if (sha256(Buffer.from(await response.arrayBuffer())) !== sha256(content)) throw new Error(`${name} differs from the package`);
    for (const [key, value] of Object.entries(isolation)) {
      if (response.headers.get(key) !== value) throw new Error(`${name}: ${key} is ${response.headers.get(key)}`);
    }
    if (name.endsWith(".wasm") && response.headers.get("content-type") !== "application/wasm") {
      throw new Error(`${name}: served as ${response.headers.get("content-type")}`);
    }
  }
}
for (let attempt = 1; ; attempt++) {
  try {
    await verify();
    break;
  } catch (error) {
    if (attempt === 6) throw error;
    console.log(`Not live yet (${error.message}), trying again`);
    await new Promise((resolve) => setTimeout(resolve, 10_000));
  }
}
console.log(`Released ${files.length} files to https://${site}.web.app/ and checked them`);
