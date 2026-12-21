import { RETRYABLE_CODES, type ProtocolErrorData } from "./schema.ts";

/**
 * `CODE: message`, once: a message that already starts with its own code (an error wrapped again, a server reply whose
 * message carries the code) is not prefixed a second time ("E_NOT_FOUND: E_NOT_FOUND: …" read like two failures).
 */
export function withCode(code: string, message: string): string {
  const prefix = `${code}:`;
  let m = message;
  while (m.startsWith(prefix)) m = m.slice(prefix.length).trimStart();
  return `${code}: ${m}`;
}

/** Error thrown by SDK/runtime code; serialises to the wire `error` object unchanged. */
export class MosioError extends Error {
  readonly code: string;
  readonly fix: string | undefined;
  readonly retryable: boolean;
  readonly details: Record<string, unknown> | undefined;
  constructor(code: string, message: string, opts: { fix?: string; retryable?: boolean; details?: Record<string, unknown>; cause?: unknown } = {}) {
    super(withCode(code, message), { cause: opts.cause });
    this.name = "MosioError";
    this.code = code;
    this.fix = opts.fix;
    this.retryable = opts.retryable ?? false;
    this.details = opts.details;
  }
  toJSON(): ProtocolErrorData {
    return { code: this.code, message: this.message.replace(/^[EW]_[A-Z0-9_]+: /, ""), fix: this.fix, retryable: this.retryable, details: this.details };
  }
  static from(e: unknown): MosioError {
    if (e instanceof MosioError) return e;
    if (e && typeof e === "object" && "code" in e && "message" in e && typeof (e as { code: unknown }).code === "string") {
      const d = e as ProtocolErrorData;
      return new MosioError(d.code, d.message, { fix: d.fix, retryable: d.retryable || RETRYABLE_CODES.has(d.code), details: d.details });
    }
    const msg = e instanceof Error ? e.message : String(e);
    const m = /^([EW]_[A-Z0-9_]+):\s*(.*)$/s.exec(msg);
    return m ? new MosioError(m[1]!, m[2]!, { cause: e }) : new MosioError("E_INTERNAL", msg, { cause: e });
  }
}

export const isCancelled = (e: unknown) => e instanceof MosioError && e.code === "E_CANCELLED";
/** a newer request replaced this one (Core supersession): not an error to show the user */
export const isSuperseded = (e: unknown) => e instanceof MosioError && e.code === "E_CANCELLED" && (e.details as { reason?: string } | undefined)?.reason === "superseded";
