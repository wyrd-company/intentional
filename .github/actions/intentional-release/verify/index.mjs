// Dispatch verification: asks Intentional Release whether this run may do
// the step it was started for. The working job does the step's work only
// when the answer is run. On stop it writes the reason to the log, does no
// work and succeeds, with the output answer stop.

import {
  call,
  describeRefusal,
  FinalError,
  input,
  log,
  main,
  notice,
  serviceUrl,
  setOutput,
} from "../service.mjs";

await main(async () => {
  const service = serviceUrl(input("service", { required: true }));
  const release = input("release", { required: true });
  const step = input("step", { required: true });
  const answer = await call({
    service,
    path: "/v1/dispatch-verification",
    body: { release, step },
    deadline: Date.now() + 10 * 60_000,
  });
  const { status, body } = answer;
  if (status === 200 && body?.answer === "run") {
    log(`Intentional Release lets this run do ${step} for ${release}.`);
    setOutput("answer", "run");
    return;
  }
  if (
    status === 200 &&
    body?.answer === "stop" &&
    typeof body.reason === "string" &&
    body.reason !== ""
  ) {
    notice(`Stopped before ${step} for ${release}: ${body.reason}`);
    setOutput("answer", "stop");
    return;
  }
  if (status === 200) {
    throw new FinalError(
      `Intentional Release answered dispatch verification with no answer this action knows: ${JSON.stringify(body)}`,
    );
  }
  throw new FinalError(
    `Intentional Release refused dispatch verification for ${step} of ${release}: ${describeRefusal(answer)}`,
  );
});
