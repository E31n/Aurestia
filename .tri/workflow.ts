// TRI durable native T3 workflow template (v1.0.0).
// Register with: tri register
// Requires T3 Workflows enabled (Settings -> Labs -> Workflows or "workflowsEnabled": true).
//
// Runtime rules (T3 Effect workflow engine):
// - Do NOT import from "effect" or "t3"; globals T3, Effect, Schema, Option are injected.
// - Use erasable TypeScript syntax only (no enum, namespace, or parameter properties).

import { execFile } from "node:child_process";

const { workflow, step, ask, stop, title, agent } = T3;

const runTri = (args: ReadonlyArray<string>, cwd: string) =>
  Effect.tryPromise({
    try: () =>
      new Promise<string>((resolve, reject) => {
        execFile("tri", [...args], { cwd, timeout: 60_000 }, (err, stdout, stderr) => {
          if (err) {
            reject(new Error(`tri ${args.join(" ")} failed: ${stderr || err.message}`));
            return;
          }
          resolve(stdout.trim());
        });
      }),
    catch: (error) => (error instanceof Error ? error : new Error(String(error))),
  });

export default workflow(
  "tri-feature",
  {
    version: 1,
    payload: Schema.Struct({
      featureId: Schema.String,
      goal: Schema.String,
      repoPath: Schema.String,
      owner: Schema.String,
      environment: Schema.String,
      resources: Schema.Array(Schema.String),
      baseBranch: Schema.String,
    }),
  },
  Effect.fn(function* (payload) {
    yield* title(`TRI: ${payload.featureId}`);

    // 1. Deterministic configuration inspection (no paid agent calls).
    const agentsSummary = yield* step(
      "inspect-registry",
      { returns: Schema.String },
      runTri(["agents", "list", "--json"], payload.repoPath),
    );

    // 2. Mandatory human confirmation gate before starting coordinated work.
    const confirm = yield* ask("confirm-session", {
      title: `Confirm TRI agent configuration for feature '${payload.featureId}'?\n\n${agentsSummary}`,
      choices: [
        "Retain existing",
        "Local execution only",
        "Cancel",
      ],
    });

    if (Option.isNone(confirm) || confirm.value.choice === "Cancel") {
      return yield* stop("TRI initialization cancelled or timed out.");
    }

    const sessionAction =
      confirm.value.choice === "Local execution only" ? "local-only" : "retain";

    // 3. Pin approved registry revision & resolved snapshot for this workflow run.
    const sessionJson = yield* step(
      "pin-session",
      { returns: Schema.String },
      runTri(
        [
          "session",
          "start",
          "--action",
          sessionAction,
          "--workflow-run-id",
          payload.featureId,
          "--non-interactive",
          "--json",
        ],
        payload.repoPath,
      ),
    );

    // 4. Atomically reserve feature and declared resources on tri/state.
    const claimArgs = [
      "claim",
      "--kind",
      "feature",
      "--id",
      payload.featureId,
      "--owner",
      payload.owner,
      "--env",
      payload.environment,
      "--run-id",
      payload.featureId,
      "--json",
      // One flag for all paths: tri 0.1.0 keeps only the last flag when it is repeated.
      ...(payload.resources.length > 0 ? ["--resources", ...payload.resources] : []),
    ];

    const claimJson = yield* step(
      "claim-feature",
      { returns: Schema.String },
      runTri(claimArgs, payload.repoPath),
    );

    // 5. Coordinate implementation through native T3 agent thread.
    // The coordinator reads the pinned snapshot and delegates subtasks via native `delegate_task`
    // using the exact providerInstanceId, model, and options recorded in sessionJson.
    const coordinatorResult = yield* agent("coordinate-feature", {
      project: payload.repoPath,
      title: `TRI Coordinator: ${payload.featureId}`,
      brief: [
        `Coordinate feature '${payload.featureId}': ${payload.goal}`,
        `Read .tri/protocol.md and .tri/resources.json before planning.`,
        `Base branch: ${payload.baseBranch}`,
        `Pinned session snapshot (do NOT re-prompt or change models mid-run):`,
        sessionJson,
        `Feature reservation (keep token private, do NOT commit it):`,
        claimJson,
        `Run deterministic validation with \`tri validate\` and return a summary with commit references, tests executed, and any open review findings.`,
      ].join("\n\n"),
    });

    // 6. Human merge approval gate before releasing reservations.
    const mergeApproval = yield* ask("approve-completion", {
      title: `Approve completion and release reservation for '${payload.featureId}'?`,
      choices: ["Approve and release", "Keep reserved for follow-up"],
    });

    const approved =
      !Option.isNone(mergeApproval) &&
      mergeApproval.value.choice === "Approve and release";

    if (approved) {
      yield* step(
        "release-feature",
        { returns: Schema.String },
        Effect.suspend(() => {
          const parsed = JSON.parse(claimJson) as {
            reservation?: { token?: string };
          };
          const token = parsed.reservation?.token ?? "";
          return runTri(
            [
              "release",
              "--kind",
              "feature",
              "--id",
              payload.featureId,
              "--token",
              token,
              "--reason",
              "approved",
              "--json",
            ],
            payload.repoPath,
          );
        }),
      );
    }

    return {
      featureId: payload.featureId,
      released: approved,
      coordinatorThread: coordinatorResult.thread,
    };
  }),
);
