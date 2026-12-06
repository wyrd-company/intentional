// ---
// relationships:
//   validates: intent-driven-polyglot-release
// ---

"use strict";

const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const { EventEmitter } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { Readable } = require("node:stream");
const { spawnSync } = require("node:child_process");
const test = require("node:test");

const installer = require("../install.js");

function temporaryDirectory() {
  return fs.mkdtempSync(path.join(os.tmpdir(), "intentional-installer-test-"));
}

function fakeGet(responses) {
  return (_url, _options, callback) => {
    const request = new EventEmitter();
    queueMicrotask(() => {
      const next = responses.shift();
      const response = Readable.from(next.body || "");
      response.statusCode = next.statusCode;
      response.headers = next.headers || {};
      callback(response);
    });
    return request;
  };
}

test("selectTarget maps only release-matrix platforms", () => {
  assert.equal(installer.selectTarget("linux", "x64").asset, "intentional-linux-x86_64.tar.gz");
  assert.equal(installer.selectTarget("linux", "arm64").asset, "intentional-linux-arm64.tar.gz");
  assert.equal(installer.selectTarget("darwin", "arm64").asset, "intentional-macos-arm64.tar.gz");
  assert.equal(installer.selectTarget("win32", "x64").asset, "intentional-windows-x86_64.zip");
  assert.throws(() => installer.selectTarget("darwin", "x64"), /unsupported platform/);
});

test("releaseUrls binds the package version and exact asset", () => {
  const target = installer.selectTarget("linux", "x64");
  assert.deepEqual(installer.releaseUrls("1.2.3", target), {
    archive:
      "https://github.com/wyrd-company/intentional/releases/download/1.2.3/intentional-linux-x86_64.tar.gz",
    checksums: "https://github.com/wyrd-company/intentional/releases/download/1.2.3/SHA256SUMS",
  });
  assert.throws(() => installer.releaseUrls("1.2.3-beta.1", target), /plain Semantic Versioning/);
});

test("download follows bounded HTTPS redirects and rejects HTTP errors", async () => {
  const directory = temporaryDirectory();
  const destination = path.join(directory, "asset");
  await installer.download("https://example.invalid/start", destination, {
    get: fakeGet([
      { statusCode: 302, headers: { location: "/next" } },
      { statusCode: 200, body: "payload" },
    ]),
    maxRedirects: 1,
  });
  assert.equal(fs.readFileSync(destination, "utf8"), "payload");

  await assert.rejects(
    installer.download("https://example.invalid/start", path.join(directory, "overflow"), {
      get: fakeGet([
        { statusCode: 302, headers: { location: "/one" } },
        { statusCode: 302, headers: { location: "/two" } },
      ]),
      maxRedirects: 1,
    }),
    /exceeded 1 redirects/,
  );
  await assert.rejects(
    installer.download("https://example.invalid/missing", path.join(directory, "missing"), {
      get: fakeGet([{ statusCode: 404 }]),
    }),
    /HTTP 404/,
  );
  await assert.rejects(
    installer.download("http://example.invalid/insecure", path.join(directory, "insecure"), {
      get: fakeGet([]),
    }),
    /non-HTTPS/,
  );
  fs.rmSync(directory, { recursive: true, force: true });
});

test("download aborts stalled HTTPS requests at the configured timeout", async () => {
  const directory = temporaryDirectory();
  const destination = path.join(directory, "stalled");
  const get = () => {
    const request = new EventEmitter();
    request.setTimeout = (_timeout, callback) => queueMicrotask(callback);
    request.destroy = (error) => request.emit("error", error);
    return request;
  };
  await assert.rejects(
    installer.download("https://example.invalid/stalled", destination, {
      get,
      timeout: 1,
    }),
    /timed out after 1ms/,
  );
  fs.rmSync(directory, { recursive: true, force: true });
});

test("checksum evidence must be unique and must match the archive", () => {
  const directory = temporaryDirectory();
  const archive = path.join(directory, "intentional-linux-x86_64.tar.gz");
  fs.writeFileSync(archive, "verified bytes");
  const digest = crypto.createHash("sha256").update("verified bytes").digest("hex");
  const expected = installer.parseChecksum(`${digest}  intentional-linux-x86_64.tar.gz\n`, path.basename(archive));
  installer.verifyChecksum(archive, expected);
  assert.throws(
    () => installer.parseChecksum("", path.basename(archive)),
    /exactly one checksum/,
  );
  assert.throws(
    () => installer.verifyChecksum(archive, "0".repeat(64)),
    /checksum mismatch/,
  );
  fs.rmSync(directory, { recursive: true, force: true });
});

test("archive boundaries reject traversal, absolute, foreign, and duplicate executable paths", () => {
  const target = installer.selectTarget("linux", "x64");
  const valid = [
    "intentional-linux-x86_64/",
    "intentional-linux-x86_64/intentional",
    "intentional-linux-x86_64/LICENSE",
  ];
  assert.equal(
    installer.validateArchiveEntries(valid, target),
    "intentional-linux-x86_64/intentional",
  );
  for (const unsafe of [
    "../intentional",
    "/intentional-linux-x86_64/intentional",
    "C:\\intentional.exe",
    "other/intentional",
    "intentional-linux-x86_64/../intentional",
  ]) {
    assert.throws(
      () => installer.validateArchiveEntries([...valid, unsafe], target),
      /unsafe path/,
    );
  }
  assert.throws(
    () => installer.validateArchiveEntries([...valid, valid[1]], target),
    /exactly one/,
  );
  assert.throws(
    () => installer.validateArchiveEntries(valid.filter((entry) => entry !== valid[1]), target),
    /exactly one/,
  );
});

test("Windows archives use the same directory-prefixed release contract", () => {
  const target = installer.selectTarget("win32", "x64");
  assert.equal(
    installer.validateArchiveEntries(
      [
        "intentional-windows-x86_64/",
        "intentional-windows-x86_64/intentional.exe",
        "intentional-windows-x86_64/LICENSE",
      ],
      target,
    ),
    "intentional-windows-x86_64/intentional.exe",
  );
  assert.throws(
    () => installer.validateArchiveEntries(["intentional.exe", "LICENSE"], target),
    /unsafe path/,
  );
});

test("archive inspection reports extraction-tool failures", () => {
  const target = installer.selectTarget("linux", "x64");
  assert.throws(
    () =>
      installer.listArchive("broken.tar.gz", target, {
        spawnSync: () => ({ status: 2, stderr: "corrupt archive", stdout: "" }),
      }),
    /tar failed: corrupt archive/,
  );
});

test("Windows archive inspection selects the system bsdtar explicitly", () => {
  const target = installer.selectTarget("win32", "x64");
  let command;
  const entries = installer.listArchive("fixture.zip", target, {
    environment: { SystemRoot: "C:\\System" },
    platform: "win32",
    spawnSync: (executable) => {
      command = executable;
      return {
        status: 0,
        stderr: "",
        stdout: "intentional-windows-x86_64/intentional.exe\n",
      };
    },
  });
  assert.equal(command, "C:\\System\\System32\\tar.exe");
  assert.deepEqual(entries, ["intentional-windows-x86_64/intentional.exe"]);
});

test("archive extraction reports its executable-size safety limit", () => {
  const target = installer.selectTarget("linux", "x64");
  assert.throws(
    () =>
      installer.extractExecutable("fixture.tar.gz", target, "/unused", {
        spawnSync: (_command, args) => {
          if (args[0] === "-tzf") {
            return {
              status: 0,
              stderr: "",
              stdout: "intentional-linux-x86_64/intentional\n",
            };
          }
          const error = new Error("output exceeded");
          error.code = "ENOBUFS";
          return { error, status: null, stderr: "", stdout: null };
        },
      }),
    new RegExp(String(installer.MAX_EXECUTABLE_BYTES)),
  );
});

test("extractExecutable places only the expected executable with executable permissions", () => {
  const directory = temporaryDirectory();
  const fixture = path.join(directory, "fixture", "intentional-linux-x86_64");
  fs.mkdirSync(fixture, { recursive: true });
  fs.writeFileSync(path.join(fixture, "intentional"), "native executable");
  fs.writeFileSync(path.join(fixture, "README.md"), "documentation");
  const archive = path.join(directory, "intentional-linux-x86_64.tar.gz");
  const packed = spawnSync(
    "tar",
    ["-czf", archive, "-C", path.join(directory, "fixture"), "intentional-linux-x86_64"],
    { encoding: "utf8" },
  );
  assert.equal(packed.status, 0, packed.stderr);

  const destination = path.join(directory, "output", "intentional-native");
  installer.extractExecutable(archive, installer.selectTarget("linux", "x64"), destination);
  assert.equal(fs.readFileSync(destination, "utf8"), "native executable");
  if (process.platform !== "win32") {
    assert.equal(fs.statSync(destination).mode & 0o111, 0o111);
  }
  assert.deepEqual(fs.readdirSync(path.dirname(destination)), ["intentional-native"]);
  fs.rmSync(directory, { recursive: true, force: true });
});

test("install verifies and extracts both staged and downloaded release archives", async (t) => {
  const directory = temporaryDirectory();
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }));
  const target = installer.selectTarget("linux", "x64");
  const fixture = path.join(directory, target.directory);
  fs.mkdirSync(fixture);
  fs.writeFileSync(path.join(fixture, target.executable), "native executable");
  const archives = path.join(directory, "archives");
  fs.mkdirSync(archives);
  const archive = path.join(archives, target.asset);
  const packed = spawnSync(
    "tar",
    ["-czf", archive, "-C", directory, target.directory],
    { encoding: "utf8" },
  );
  assert.equal(packed.status, 0, packed.stderr);
  const checksumFile = path.join(archives, "SHA256SUMS");
  const digest = crypto.createHash("sha256").update(fs.readFileSync(archive)).digest("hex");
  fs.writeFileSync(checksumFile, `${digest}  ${target.asset}\n`);

  const options = { packageMetadata: { version: "1.2.3" }, target };
  const staged = {
    ...options,
    environment: { INTENTIONAL_RELEASE_FILES: archives },
    packageRoot: path.join(directory, "staged"),
    download: () => assert.fail("staged install requested a download"),
  };
  const installed = await installer.install(staged);
  assert.equal(fs.readFileSync(installed, "utf8"), "native executable");

  const relative = await installer.install({
    ...staged,
    environment: { INTENTIONAL_RELEASE_FILES: "archives", INIT_CWD: directory },
    packageRoot: path.join(directory, "relative"),
  });
  assert.equal(fs.readFileSync(relative, "utf8"), "native executable");

  const downloads = [];
  const downloaded = await installer.install({
    ...options,
    environment: {},
    packageRoot: path.join(directory, "downloaded"),
    download: (url, destination) => {
      downloads.push(url);
      fs.copyFileSync(path.join(archives, path.basename(new URL(url).pathname)), destination);
    },
  });
  const expectedUrls = installer.releaseUrls(options.packageMetadata.version, target);
  assert.deepEqual(downloads, [expectedUrls.checksums, expectedUrls.archive]);
  assert.equal(fs.readFileSync(downloaded, "utf8"), "native executable");

  fs.appendFileSync(archive, "tampered");
  await assert.rejects(installer.install(staged), /checksum mismatch/);
  assert.equal(fs.readFileSync(installed, "utf8"), "native executable");
  fs.rmSync(checksumFile);
  await assert.rejects(installer.install(staged), /ENOENT.*SHA256SUMS/);
});
