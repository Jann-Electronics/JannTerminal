// HTTP / WebSocket base of the JANN Terminal server.
//
// The page always comes from the server itself (the desktop window loads it from
// http://127.0.0.1:<port>), so its host is the server. Anything else (a file://
// page, an empty host) falls back to localhost:8081.
const isHttp = location.protocol === 'http:' || location.protocol === 'https:';
const origin = isHttp && location.host ? location.host : '127.0.0.1:8081';
const secure = location.protocol === 'https:';

export const BASE = `${secure ? 'https' : 'http'}://${origin}`;
export const WS_BASE = `${secure ? 'wss' : 'ws'}://${origin}`;

/** set by AccessService: the server answered 401 (a PIN is needed: this device has no session) */
export const authHooks = { denied: () => {} };

function json<T>(res: Response): Promise<T> {
  if (res.status === 401) authHooks.denied();
  return res.json();
}

export async function getJson<T = any>(path: string): Promise<T> {
  return json(await fetch(`${BASE}${path}`));
}

export async function post<T = any>(path: string): Promise<T> {
  return json(await fetch(`${BASE}${path}`, { method: 'POST' }));
}

export async function postJson<T = any>(path: string, body: unknown): Promise<T> {
  return json(await fetch(`${BASE}${path}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  }));
}

export async function postForm<T = any>(path: string, form: FormData): Promise<T> {
  return json(await fetch(`${BASE}${path}`, { method: 'POST', body: form }));
}

export const enc = encodeURIComponent;
