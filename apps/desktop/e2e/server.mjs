// A Git server on this computer that wants a name and a password.

import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:http";
import { join } from "node:path";

/** Serves the repositories in `folder`. Returns its address and how to stop it. */
export async function serveGit(folder, env, { user, password }) {
  const backend = join(execFileSync("git", ["--exec-path"], { env, encoding: "utf8" }).trim(), "git-http-backend");
  const wanted = `Basic ${Buffer.from(`${user}:${password}`).toString("base64")}`;
  const server = createServer((request, response) => {
    if (request.headers.authorization !== wanted) {
      response.writeHead(401, { "WWW-Authenticate": 'Basic realm="shop"' }).end();
      return;
    }
    const url = new URL(request.url, "http://localhost");
    const git = spawn(backend, {
      env: {
        ...env, GIT_PROJECT_ROOT: folder, GIT_HTTP_EXPORT_ALL: "1", REMOTE_USER: user, REQUEST_METHOD: request.method, PATH_INFO: url.pathname, QUERY_STRING: url.search.slice(1),
        CONTENT_TYPE: request.headers["content-type"] ?? "", HTTP_CONTENT_ENCODING: request.headers["content-encoding"] ?? "", GIT_PROTOCOL: request.headers["git-protocol"] ?? "",
        ...(request.headers["content-length"] && { CONTENT_LENGTH: request.headers["content-length"] }),
      },
      stdio: ["pipe", "pipe", "ignore"],
    });
    request.pipe(git.stdin);
    const parts = [];
    git.stdout.on("data", (part) => parts.push(part));
    git.on("close", () => {
      const answer = Buffer.concat(parts);
      const end = answer.indexOf("\r\n\r\n");
      const headers = Object.fromEntries(answer.subarray(0, end).toString().split("\r\n").map((line) => line.split(/:\s*/, 2)));
      const { Status = "200", ...rest } = headers;
      response.writeHead(Number.parseInt(Status, 10), rest).end(answer.subarray(end + 4));
    });
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return { address: `http://127.0.0.1:${server.address().port}`, close: () => server.close() };
}
