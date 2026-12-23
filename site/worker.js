// Only runs for videos. Cloudflare sends a whole file even when asked for a part of it, and Safari
// and iMessage don't play a video like that.
export default {
  async fetch(request, env) {
    const whole = await env.ASSETS.fetch(request);
    if (whole.status !== 200) return whole;
    const headers = new Headers(whole.headers);
    headers.set("accept-ranges", "bytes");

    const range = request.headers.get("range")?.match(/^bytes=(\d*)-(\d*)$/);
    const same = request.headers.get("if-range") ?? headers.get("etag");
    if (request.method !== "GET" || !range || !(range[1] || range[2]) || same !== headers.get("etag")) {
      return new Response(whole.body, { headers });
    }

    const file = await whole.arrayBuffer();
    const size = file.byteLength;
    // "-500" asks for the last 500 bytes.
    const start = range[1] ? Number(range[1]) : Math.max(0, size - Number(range[2]));
    const end = range[1] && range[2] ? Math.min(Number(range[2]), size - 1) : size - 1;
    headers.delete("content-length");
    if (start > end) {
      headers.set("content-range", `bytes */${size}`);
      return new Response(null, { status: 416, headers });
    }
    headers.set("content-range", `bytes ${start}-${end}/${size}`);
    return new Response(file.slice(start, end + 1), { status: 206, headers });
  },
};
