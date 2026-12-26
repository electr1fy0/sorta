// get.trysorta.app, a Cloudflare Worker. It hands out the installer and counts installs in Umami.
//
//   /                 install.sh or install.ps1, by who asks. Browsers go to the website.
//   /0.10.0/<file>    counts one install, then sends the installer on to that file on GitHub.
//
// It also sends www.trysorta.app to trysorta.app.
//
// The app updates itself straight from GitHub, so updates aren't counted. Umami gets the system,
// processor and version, and nothing about the person: no IP address and no browser.
//
// To publish a change: npm install, then npx cf deploy, in this folder.

const scripts = "https://raw.githubusercontent.com/electr1fy0/sorta/main/";
const releases = "https://github.com/electr1fy0/sorta/releases/download/";
const website = "5f7122b0-e217-4c4b-aa9b-a2ddff0d490c";
const download = /^\/(\d+\.\d+\.\d+)\/(sorta-app-(macos|linux|windows)-(aarch64|x86_64)(?:\.dmg|\.AppImage|-setup\.exe))$/;
const systems = { macos: "macOS", linux: "Linux", windows: "Windows" };
const endings = { macos: ".dmg", linux: ".AppImage", windows: "-setup.exe" };

const go = (to) => new Response(null, { status: 302, headers: { location: to, "cache-control": "no-store" } });

async function count(system, processor, version) {
  const payload = {
    website,
    hostname: "get.trysorta.app",
    url: "/",
    name: "Install",
    data: { system: systems[system], processor, version },
  };
  await fetch("https://gateway.umami.is/api/send", {
    method: "POST",
    // Umami drops anything that doesn't look like a browser.
    headers: { "content-type": "application/json", "user-agent": "Mozilla/5.0 (X11; Linux x86_64)" },
    body: JSON.stringify({ type: "event", payload }),
  });
}

async function script(request) {
  const agent = request.headers.get("user-agent") ?? "";
  const windows = agent.includes("PowerShell");
  if (!windows && request.headers.get("accept")?.includes("text/html")) return go("https://trysorta.app/");
  const found = await fetch(scripts + (windows ? "install.ps1" : "install.sh"), { cf: { cacheTtl: 300 } });
  if (!found.ok) return new Response("Couldn't reach GitHub.\n", { status: 502 });
  return new Response(found.body, { headers: { "content-type": "text/plain; charset=utf-8", "cache-control": "no-store" } });
}

export default {
  async fetch(request, env, context) {
    if (request.method !== "GET" && request.method !== "HEAD") return new Response(null, { status: 405 });
    const { hostname, pathname, search } = new URL(request.url);
    if (hostname.startsWith("www.")) return Response.redirect(`https://trysorta.app${pathname}${search}`, 301);
    if (pathname === "/") return script(request);
    const [, version, file, system, processor] = pathname.match(download) ?? [];
    // Each system has its own kind of file, and anything else isn't an install.
    if (!file?.endsWith(endings[system])) return new Response("Not found\n", { status: 404 });
    // The install goes on whether or not the count arrives.
    if (request.method === "GET") context.waitUntil(count(system, processor, version).catch(() => {}));
    return go(`${releases}v${version}/${file}`);
  },
};
