/**
 * Error reporting to Sentry (project mosio-studio-frontend). Off unless the Studio host hands out a DSN: a deployment
 * turns it on with STUDIO_SENTRY_FRONTEND_DSN (mso does); on someone's own machine it stays off until they opt in.
 *
 * What is sent: the error, its code, the Studio and Core version, the browser, and a replay of the moments before an
 * error with every text masked and every image and video blocked. What is never sent: project content, absolute
 * paths, tokens (they are scrubbed in beforeSend / beforeBreadcrumb), or anything that identifies the person.
 */
import * as Sentry from "@sentry/react";

export interface TelemetryConfig {
  dsn: string;
  environment: string;
  release?: string | null;
}

let started = false;

/** absolute paths, tokens and nonces out of any string that leaves the machine */
export function scrub(s: string): string {
  return s
    .replace(/(?:\/(?:home|Users|data|root|tmp|var|opt|mnt|srv)\/[^\s:'"`)]+)/g, "<path>")
    .replace(/[A-Za-z]:\\[^\s:'"`)]+/g, "<path>")
    .replace(/((?:token|mosio_nonce|nonce|key|secret|password|authorization)=)[^&\s"']+/gi, "$1<redacted>")
    .replace(/\b[0-9a-f]{40,}\b/gi, "<hex>");
}

function scrubEvent<T extends Sentry.ErrorEvent>(e: T): T {
  if (e.message) e.message = scrub(e.message);
  for (const ex of e.exception?.values ?? []) {
    if (ex.value) ex.value = scrub(ex.value);
  }
  if (e.request?.url) e.request.url = scrub(e.request.url);
  if (e.request) {
    delete e.request.headers;
    delete e.request.cookies;
    if (typeof e.request.query_string === "string") e.request.query_string = scrub(e.request.query_string);
  }
  delete e.user;
  return e;
}

export function startTelemetry(cfg: TelemetryConfig | null | undefined) {
  if (started || !cfg?.dsn) return;
  started = true;
  const dev = cfg.environment === "development";
  Sentry.init({
    dsn: cfg.dsn,
    environment: cfg.environment,
    ...(cfg.release ? { release: cfg.release } : {}),
    integrations: [
      Sentry.browserTracingIntegration(),
      // only the moments around an error, with all text masked and media blocked (no project content leaves)
      Sentry.replayIntegration({ maskAllText: true, maskAllInputs: true, blockAllMedia: true }),
      // the form opens from the Studio's own "Send feedback" entries; no floating button over the editor
      Sentry.feedbackIntegration({ colorScheme: "system", autoInject: false, showBranding: false, isNameRequired: false, isEmailRequired: false }),
    ],
    tracesSampleRate: dev ? 1.0 : 0.1,
    // the Studio's own API only: the preview origins run untrusted composition code
    tracePropagationTargets: [/^\/__studio\//],
    replaysSessionSampleRate: 0,
    replaysOnErrorSampleRate: 1.0,
    beforeSend: (e) => scrubEvent(e),
    beforeBreadcrumb: (b) => {
      if (b.message) b.message = scrub(b.message);
      if (b.data && typeof b.data.url === "string") b.data.url = scrub(b.data.url);
      return b;
    },
  });
}

export const telemetryOn = () => started;

/** an error the person saw (a player error, an error toast) or one that broke a view */
export function reportError(e: unknown, context: { code?: string | null; where: string; detail?: string } = { where: "studio" }) {
  if (!started) return;
  const err = e instanceof Error ? e : new Error(String(e));
  Sentry.withScope((s) => {
    s.setTag("where", context.where);
    if (context.code) s.setTag("code", context.code);
    if (context.detail) s.setExtra("detail", scrub(context.detail));
    // one issue per code and place, not one per message variant
    if (context.code) s.setFingerprint([context.where, context.code]);
    Sentry.captureException(err);
  });
}

/** the feedback form (with the last error attached by Sentry when there was one) */
export async function openFeedback() {
  if (!started) return false;
  const fb = Sentry.getFeedback();
  if (!fb) return false;
  const form = await fb.createForm({ formTitle: "Send feedback", messagePlaceholder: "What happened, and what did you expect?", submitButtonLabel: "Send", successMessageText: "Thanks, the team got it." });
  form.appendToDom();
  form.open();
  return true;
}

/** React 19 root error hooks (uncaught, caught by a boundary, recovered) */
export const rootErrorHandlers = {
  onUncaughtError: Sentry.reactErrorHandler(),
  onCaughtError: Sentry.reactErrorHandler(),
  onRecoverableError: Sentry.reactErrorHandler(),
};
