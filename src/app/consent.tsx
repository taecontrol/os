import { useMutation, useQuery } from "@tanstack/react-query";
import { useParams, useSearch } from "@tanstack/react-router";
import { Button } from "@ui-sdk/react/button";
import { Field, FieldLabel } from "@ui-sdk/react/field";
import { Input } from "@ui-sdk/react/input";
import { Switch, SwitchThumb } from "@ui-sdk/react/switch";
import * as React from "react";
import { call, failureOf, refusedWith } from "./api.ts";
import { ownerRefusals } from "./failures.ts";
import { countGraphemes, timeOfDay } from "./format.ts";
import { Spinner } from "./icons.tsx";
import { capabilitiesQuery, type ConsentRequest, consentQuery } from "./queries.ts";
import { Brand, useWide } from "./shell.tsx";

export const refusalReasons = ["client_not_allowed", "invalid_request", "unavailable"] as const;

const nameLimit = 64;

const Standalone = ({ title, children }: { title: string; children?: React.ReactNode }) => (
  <main className="wall">
    <Brand />
    <h1>{title}</h1>
    {children}
  </main>
);

const refusalLine: Record<(typeof refusalReasons)[number], string> = {
  client_not_allowed: "OS does not accept connections from this app.",
  invalid_request: "The app sent a request OS could not read.",
  unavailable: "OS could not answer. Start again from the app in a moment.",
};

export const ConsentRefusedScreen = () => {
  const { reason } = useSearch({ from: "/consent/refused" });
  return (
    <Standalone title="Not connected">
      <p className="muted">{refusalLine[reason]}</p>
    </Standalone>
  );
};

const Closed = () => (
  <Standalone title="This request is closed">
    <p className="muted">It expired or was already answered. Start again from the app.</p>
  </Standalone>
);

type Decision =
  | { readonly decision: "allow"; readonly name: string; readonly grants: ReadonlyArray<string> }
  | { readonly decision: "deny" };

const consumesRequest = (code: string, decision: Decision) =>
  decision.decision === "allow" && code === "unavailable";

const ConsentForm = ({
  requestId,
  request,
  closed,
}: {
  requestId: string;
  request: ConsentRequest;
  closed: boolean;
}) => {
  const wide = useWide();
  const catalog = useQuery(capabilitiesQuery).data;
  const [name, setName] = React.useState(request.client.name);
  const [granted, setGranted] = React.useState<ReadonlySet<string>>(new Set());
  const [problem, setProblem] = React.useState<string | null>(null);
  const [ending, setEnding] = React.useState<"closed" | "unfinished" | null>(null);
  const decide = useMutation({
    meta: { handlesRefusal: consumesRequest },
    mutationFn: (decision: Decision) =>
      call((owner) =>
        owner.decideConsent({
          params: { id: requestId },
          payload:
            decision.decision === "deny"
              ? { decision: "deny" }
              : {
                  decision: "allow",
                  name: decision.name,
                  ...(decision.grants.length === 0
                    ? {}
                    : {
                        grants: decision.grants.map((capability) => ({
                          capability,
                          mode: "allow" as const,
                        })),
                      }),
                },
        }),
      ),
  });

  const redirectUrl = decide.data?.redirectUrl;
  React.useEffect(() => {
    if (redirectUrl !== undefined) window.location.assign(redirectUrl);
  }, [redirectUrl]);

  const decided = decide.isSuccess;
  React.useEffect(() => {
    if (!decided) return;
    const restored = (event: PageTransitionEvent) => {
      if (event.persisted) setEnding("closed");
    };
    window.addEventListener("pageshow", restored);
    return () => window.removeEventListener("pageshow", restored);
  }, [decided]);

  const trimmed = name.trim();
  const length = countGraphemes(trimmed);
  const nameValid = length > 0 && length <= nameLimit;

  const submit = async (decision: Decision) => {
    setProblem(null);
    try {
      await decide.mutateAsync(decision);
    } catch (error) {
      const failure = failureOf(error);
      if (failure.kind === "unanswered" || failure.kind === "unexpected") {
        return setProblem(
          "OS couldn't confirm your decision. Try again to check whether it went through.",
        );
      }
      if (failure.kind !== "refused") return;
      if (failure.code === "consent_not_found") return setEnding("closed");
      if (failure.code === "invalid_request" || failure.code === "capability_not_found") {
        return setProblem(
          "OS couldn't accept this. Check the name and the permissions, then try again.",
        );
      }
      if (consumesRequest(failure.code, decision) || !ownerRefusals.has(failure.code)) {
        return setEnding("unfinished");
      }
    }
  };

  if (ending === "closed") return <Closed />;
  if (decide.isSuccess) {
    return decide.variables.decision === "allow" ? (
      <Standalone title="Connected">
        <p className="muted">You can go back to {request.client.name}.</p>
      </Standalone>
    ) : (
      <Standalone title="Not connected">
        <p className="muted">{request.client.name} got no access to OS.</p>
      </Standalone>
    );
  }
  if (ending === "unfinished") {
    return (
      <Standalone title="Not connected">
        <p className="muted">OS could not finish. Start again from the app.</p>
      </Standalone>
    );
  }
  if (closed && !decide.isPending) return <Closed />;

  const deciding = decide.isPending ? decide.variables.decision : null;

  return (
    <main className="wall">
      <Brand />
      <div className="head-text">
        <h1>{request.client.name} wants to connect</h1>
        <p className="muted">
          From <code>{request.client.domain}</code>. Returns to <code>{request.redirect.host}</code>
          .
        </p>
      </div>

      <div className="panel form">
        <Field>
          <span className="field-top">
            <FieldLabel>Connection name</FieldLabel>
            <span className="muted small" data-over={length > nameLimit ? "" : undefined}>
              {length}/{nameLimit}
            </span>
          </span>
          <Input
            value={name}
            disabled={decide.isPending}
            autoComplete="off"
            onChange={(event) => setName(event.target.value)}
          />
        </Field>
      </div>

      <section className="panel">
        <h2 className="panel-label">Permissions</h2>
        {catalog === undefined && (
          <div className="setting" aria-busy="true">
            <div className="setting-main" />
          </div>
        )}
        {catalog?.map((capability) => (
          <div className="setting" key={capability.id}>
            <label className="setting-main">
              <span className="setting-text">
                <span className="setting-title">{capability.title}</span>
                <span className="muted">{capability.description}</span>
              </span>
              <Switch
                checked={granted.has(capability.id)}
                disabled={decide.isPending}
                onCheckedChange={(on) =>
                  setGranted((current) => {
                    const next = new Set(current);
                    if (on) next.add(capability.id);
                    else next.delete(capability.id);
                    return next;
                  })
                }
              >
                <SwitchThumb />
              </Switch>
            </label>
          </div>
        ))}
      </section>

      <p className="muted lifetime">
        Lasts {request.expiresInDays} days, then {request.client.name} asks again.
      </p>

      {request.redirect.loopback && !wide && (
        <p className="callout">Approve this on the computer where the request started.</p>
      )}

      {problem !== null && (
        <p className="callout" role="alert">
          {problem}
        </p>
      )}

      <div className="form-actions">
        <Button
          className="btn"
          disabled={deciding === "allow"}
          pendingAnnouncement="Denying"
          onClick={() => submit({ decision: "deny" })}
        >
          <span className="btn-label">Deny</span>
          <span className="btn-wait">
            <Spinner />
          </span>
        </Button>
        <Button
          className="btn solid"
          disabled={!nameValid || catalog === undefined || deciding === "deny"}
          pendingAnnouncement="Connecting"
          onClick={() => submit({ decision: "allow", name: trimmed, grants: [...granted] })}
        >
          <span className="btn-label">Allow</span>
          <span className="btn-wait">
            <Spinner />
          </span>
        </Button>
      </div>
      <p className="muted small">This request closes at {timeOfDay(request.expiresAt)}.</p>
    </main>
  );
};

export const ConsentScreen = () => {
  const { requestId } = useParams({ from: "/consent/$requestId" });
  const query = useQuery(consentQuery(requestId));
  const closed = refusedWith(query.error, "consent_not_found");
  if (query.data === undefined) {
    if (closed) return <Closed />;
    return (
      <main className="wall" aria-busy="true">
        <Brand />
      </main>
    );
  }
  return <ConsentForm key={requestId} requestId={requestId} request={query.data} closed={closed} />;
};
