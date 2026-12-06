// Shared by the intentional-release actions: reads action inputs, writes
// step outputs, and calls Intentional Release signed in with the run's GitHub
// Actions OIDC token, as docs/specifications/release-messages.yml in
// wyrd-company/intentional-release defines.

import { randomUUID } from "node:crypto";
import { appendFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

// An answer that the same call would get again, such as a refusal.
export class FinalError extends Error {}

export const input = (name, { required = false } = {}) => {
  const value = (process.env[`INPUT_${name.toUpperCase()}`] ?? "").trim();
  if (required && value === "") {
    throw new FinalError(`Input required and not supplied: ${name}`);
  }
  return value;
};

export const setOutput = (name, value) => {
  const delimiter = `ghadelimiter_${randomUUID()}`;
  appendFileSync(
    process.env.GITHUB_OUTPUT,
    `${name}<<${delimiter}\n${value}\n${delimiter}\n`,
  );
};

// A workflow command's data escapes %, CR and LF.
const escapeData = (text) =>
  String(text)
    .replaceAll("%", "%25")
    .replaceAll("\r", "%0D")
    .replaceAll("\n", "%0A");
export const log = (text) => console.log(text);
export const notice = (text) => console.log(`::notice::${escapeData(text)}`);

// The service URL, which is also the OIDC token's audience. Only a loopback
// address may use plain HTTP, for tests.
export const serviceUrl = (text) => {
  const url = new URL(text);
  const loopback = ["127.0.0.1", "localhost", "[::1]"].includes(url.hostname);
  if (url.protocol !== "https:" && !(loopback && url.protocol === "http:")) {
    throw new FinalError(`The service URL must use HTTPS: ${text}`);
  }
  return text.replace(/\/+$/, "");
};

const oidcToken = async (audience) => {
  const url = process.env.ACTIONS_ID_TOKEN_REQUEST_URL;
  const token = process.env.ACTIONS_ID_TOKEN_REQUEST_TOKEN;
  if (!url || !token) {
    throw new FinalError(
      "This job has no GitHub Actions OIDC token. Give it the permission id-token: write.",
    );
  }
  const response = await fetch(
    `${url}&audience=${encodeURIComponent(audience)}`,
    {
      headers: { Authorization: `bearer ${token}` },
      signal: AbortSignal.timeout(30_000),
    },
  );
  if (!response.ok) {
    throw new Error(`GitHub issued no OIDC token: HTTP ${response.status}`);
  }
  const { value } = await response.json();
  if (typeof value !== "string" || value === "") {
    throw new Error("GitHub issued no OIDC token: the response holds none");
  }
  return value;
};

const readBody = async (response) => {
  const text = await response.text();
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
};

// Posts body as JSON to the service's path, with a new OIDC token for each
// attempt, and returns the first answer: any response but a 429 or 5xx. A
// 429, a 5xx or no response is no answer, so the call is sent again, waiting
// longer each time, until the deadline passes.
export const call = async ({
  service,
  path,
  body,
  deadline,
  firstDelay = 2_000,
  maxDelay = 60_000,
  wait = sleep,
}) => {
  let delay = firstDelay;
  for (let attempt = 1; ; attempt += 1) {
    let missing;
    try {
      const token = await oidcToken(service);
      const response = await fetch(`${service}${path}`, {
        method: "POST",
        headers: {
          Authorization: `Bearer ${token}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify(body),
        signal: AbortSignal.timeout(30_000),
      });
      if (response.status !== 429 && response.status < 500) {
        return { status: response.status, body: await readBody(response) };
      }
      missing = `HTTP ${response.status}`;
      const retryAfter = Number(response.headers.get("retry-after"));
      if (Number.isFinite(retryAfter) && retryAfter > 0) {
        delay = Math.max(delay, Math.min(retryAfter * 1_000, maxDelay));
      }
    } catch (error) {
      if (error instanceof FinalError) throw error;
      missing = error.message;
    }
    if (Date.now() + delay > deadline) {
      throw new Error(
        `Intentional Release did not answer ${path} after ${attempt} attempts. Last: ${missing}`,
      );
    }
    log(
      `Intentional Release did not answer ${path} (${missing}). Trying again in ${delay / 1_000}s.`,
    );
    await wait(delay);
    delay = Math.min(delay * 2, maxDelay);
  }
};

export const describeRefusal = ({ status, body }) =>
  typeof body === "object" && body !== null && body.error
    ? `HTTP ${status} ${body.error}: ${body.detail}`
    : `HTTP ${status}: ${typeof body === "string" ? body : JSON.stringify(body)}`;

// Runs an action's main function, and fails the step with its error.
export const main = async (action) => {
  try {
    await action();
  } catch (error) {
    console.log(`::error::${escapeData(error.message)}`);
    process.exitCode = 1;
  }
};
