// Sends the workflow's event to Intentional Release, and sends it again until
// the service accepts it. A refusal, or no answer by the deadline, fails the
// job, so a run whose event never reached the service shows as failed.

import {
  call,
  describeRefusal,
  FinalError,
  input,
  log,
  main,
  serviceUrl,
} from "../service.mjs";

await main(async () => {
  const service = serviceUrl(input("service", { required: true }));
  const type = input("type", { required: true });
  const release = input("release", { required: true });
  const step = input("step");
  let body;
  try {
    body = JSON.parse(input("body") || "{}");
  } catch (error) {
    throw new FinalError(`The event body is not JSON: ${error.message}`);
  }
  const event = { type, release, ...(step ? { step } : {}), body };
  const answer = await call({
    service,
    path: "/v1/events",
    body: event,
    deadline: Date.now() + 20 * 60_000,
  });
  if (answer.status !== 202) {
    throw new FinalError(
      `Intentional Release refused ${type} for ${release}: ${describeRefusal(answer)}`,
    );
  }
  log(
    `Intentional Release accepted ${type}${step ? ` ${step}` : ""} for ${release}.`,
  );
});
