import { EXIT_CODE, type ExitCode } from "./exit-codes.js";

export type ErrorCode =
  | "INVALID_INPUT"
  | "UNSUPPORTED_NODE_VERSION"
  | "AUTH_FAILED"
  | "FORBIDDEN"
  | "NETWORK_ERROR"
  | "CONFLICT"
  | "NOT_FOUND"
  | "API_ERROR"
  | "UNKNOWN_ERROR";

/**
 * How much is known about whether the operation took effect.
 * - "not-started": rejected before any remote change could happen
 * - "failed": the server definitively rejected the request; no change landed
 * - "partial": some operations landed and others did not (bulk/import)
 * - "unknown": the change may or may not have landed (e.g. write timeout)
 */
export type ErrorOutcome = "not-started" | "failed" | "partial" | "unknown";

export type NextActionCode =
  | "fix-input"
  | "fix-credentials"
  | "fix-permissions"
  | "fix-environment"
  | "resolve-conflict"
  | "retry"
  | "verify-state"
  | "inspect-details";

/**
 * Structured recovery guidance attached to every error so AI/CI consumers
 * can branch without reading prose guidance.
 * `safeToRepeat` means re-running the same command cannot duplicate or
 * compound a change that may already have landed; it does not promise the
 * re-run will succeed (that is what `nextAction` and `retryable` describe).
 */
export type ErrorRecovery = {
  outcome: ErrorOutcome;
  safeToRepeat: boolean;
  nextAction: {
    code: NextActionCode;
    message: string;
  };
};

export type OperationKind = "read" | "write";

export type JsonErrorShape = {
  code: ErrorCode;
  message: string;
  details?: unknown;
  retryable: boolean;
  outcome: ErrorOutcome;
  safeToRepeat: boolean;
  nextAction: ErrorRecovery["nextAction"];
};

/**
 * - "verbose": shown with --verbose (and for API_ERROR in JSON mode)
 * - "always": always shown
 * - "verbose-only": shown only with --verbose, even for API_ERROR in JSON mode
 */
export type ErrorDetailsVisibility = "verbose" | "always" | "verbose-only";

export class CliError extends Error {
  readonly code: ErrorCode;
  readonly exitCode: ExitCode;
  readonly details?: unknown;
  readonly retryable: boolean;
  readonly detailsVisibility: ErrorDetailsVisibility;
  /** Detail fields that are always safe to show, merged into `details`. */
  readonly alwaysDetails?: Record<string, unknown>;
  readonly recovery: ErrorRecovery;

  constructor(params: {
    code: ErrorCode;
    message: string;
    exitCode: ExitCode;
    details?: unknown;
    retryable?: boolean;
    detailsVisibility?: ErrorDetailsVisibility;
    /**
     * Detail fields shown even without --verbose (e.g. import progress,
     * the id of a content that was created before a later step failed).
     * The main `details` keep their own visibility.
     */
    alwaysDetails?: Record<string, unknown>;
    /** Whether the failing operation reads or writes; sharpens recovery. */
    operation?: OperationKind;
    /** HTTP status behind the error, when the server answered. */
    httpStatus?: number;
    /** Explicit recovery, overriding the derivation from code/status. */
    recovery?: ErrorRecovery;
  }) {
    super(params.message);
    this.name = "CliError";
    this.code = params.code;
    this.exitCode = params.exitCode;
    this.details = params.details;
    this.retryable = Boolean(params.retryable);
    this.detailsVisibility = params.detailsVisibility ?? "verbose";
    this.alwaysDetails = params.alwaysDetails;
    this.recovery =
      params.recovery ??
      deriveRecovery({
        code: params.code,
        operation: params.operation,
        httpStatus: params.httpStatus,
      });
  }

  toJson(options?: { includeDetails?: boolean; verbose?: boolean }): JsonErrorShape {
    const payload: JsonErrorShape = {
      code: this.code,
      message: this.message,
      retryable: this.retryable,
      outcome: this.recovery.outcome,
      safeToRepeat: this.recovery.safeToRepeat,
      nextAction: this.recovery.nextAction,
    };

    const includeMainDetails =
      this.details !== undefined &&
      (this.detailsVisibility === "always" ||
        (this.detailsVisibility === "verbose" && Boolean(options?.includeDetails)) ||
        (this.detailsVisibility === "verbose-only" && Boolean(options?.verbose)));
    if (includeMainDetails && this.alwaysDetails) {
      payload.details =
        typeof this.details === "object" && this.details !== null && !Array.isArray(this.details)
          ? { ...(this.details as Record<string, unknown>), ...this.alwaysDetails }
          : { cause: this.details, ...this.alwaysDetails };
    } else if (includeMainDetails) {
      payload.details = this.details;
    } else if (this.alwaysDetails) {
      payload.details = this.alwaysDetails;
    }

    return payload;
  }
}

function recovery(
  outcome: ErrorOutcome,
  safeToRepeat: boolean,
  code: NextActionCode,
  message: string,
): ErrorRecovery {
  return { outcome, safeToRepeat, nextAction: { code, message } };
}

export function deriveRecovery(params: {
  code: ErrorCode;
  operation?: OperationKind;
  httpStatus?: number;
}): ErrorRecovery {
  const { code, operation, httpStatus } = params;
  const isRead = operation === "read";

  switch (code) {
    case "INVALID_INPUT":
      return recovery(
        "not-started",
        true,
        "fix-input",
        "Fix the input or options before re-running; repeating unchanged will fail the same way.",
      );
    case "UNSUPPORTED_NODE_VERSION":
      return recovery(
        "not-started",
        true,
        "fix-environment",
        "Switch to a supported Node.js version, then re-run.",
      );
    case "AUTH_FAILED":
      return recovery(
        httpStatus === undefined ? "not-started" : "failed",
        true,
        "fix-credentials",
        "Check the API key and auth resolution, then re-run. No change was applied.",
      );
    case "FORBIDDEN":
      return recovery(
        "failed",
        true,
        "fix-permissions",
        "Verify the API key scope and endpoint permissions, then re-run. No change was applied.",
      );
    case "NOT_FOUND":
      return recovery(
        "failed",
        true,
        "fix-input",
        "Check the endpoint and content id. The target was not found, so nothing changed.",
      );
    case "CONFLICT":
      return recovery(
        "failed",
        false,
        "resolve-conflict",
        "Re-read the current state and resolve the conflict; retry only when repeating the write is safe.",
      );
    case "NETWORK_ERROR": {
      // 425/429 mean the server answered without applying the request.
      if (httpStatus === 425 || httpStatus === 429) {
        return recovery("failed", true, "retry", "The request was not applied. Wait, then retry.");
      }
      if (isRead) {
        return recovery("failed", true, "retry", "The read did not complete. Retry it.");
      }
      return recovery(
        "unknown",
        false,
        "verify-state",
        "The outcome is unknown: the change may already have landed. Verify the current state before repeating the write.",
      );
    }
    case "API_ERROR": {
      if (httpStatus !== undefined && httpStatus < 500) {
        return recovery(
          "failed",
          true,
          "fix-input",
          "The server rejected the request; inspect the error details and fix the request before re-running.",
        );
      }
      if (isRead) {
        return recovery("failed", true, "retry", "The read failed on the server side. Retry it.");
      }
      return recovery(
        "unknown",
        false,
        "verify-state",
        "The outcome is unknown: the change may already have landed. Verify the current state before repeating the write.",
      );
    }
    case "UNKNOWN_ERROR":
      return recovery(
        "unknown",
        false,
        "inspect-details",
        "Inspect the error details and any partial results. For writes, verify the remote state before retrying.",
      );
  }
}

/** Clone an error with explicit recovery (and optionally new details). */
export function withRecovery(
  error: CliError,
  nextRecovery: ErrorRecovery,
  overrides?: {
    details?: unknown;
    detailsVisibility?: ErrorDetailsVisibility;
    alwaysDetails?: Record<string, unknown>;
  },
): CliError {
  return new CliError({
    code: error.code,
    message: error.message,
    exitCode: error.exitCode,
    retryable: error.retryable,
    details: overrides?.details ?? error.details,
    detailsVisibility: overrides?.detailsVisibility ?? error.detailsVisibility,
    alwaysDetails: overrides?.alwaysDetails ?? error.alwaysDetails,
    recovery: nextRecovery,
  });
}

const NETWORK_NAMES = new Set(["AbortError", "FetchError"]);

function isLikelyNetworkError(err: unknown): boolean {
  if (!(err instanceof Error)) {
    return false;
  }

  if (NETWORK_NAMES.has(err.name)) {
    return true;
  }

  const code = (err as NodeJS.ErrnoException).code;
  if (typeof code === "string") {
    return ["ECONNRESET", "ECONNREFUSED", "ENOTFOUND", "ETIMEDOUT", "EAI_AGAIN"].includes(code);
  }

  return false;
}

export function fromHttpStatus(
  status: number,
  message: string,
  details?: unknown,
  options?: { operation?: OperationKind },
): CliError {
  const context = { operation: options?.operation, httpStatus: status };
  if (status === 401) {
    return new CliError({
      code: "AUTH_FAILED",
      message,
      details,
      exitCode: EXIT_CODE.AUTH,
      ...context,
      retryable: false,
    });
  }

  if (status === 403) {
    return new CliError({
      code: "FORBIDDEN",
      message,
      details,
      exitCode: EXIT_CODE.PERMISSION,
      ...context,
      retryable: false,
    });
  }

  if (status === 404) {
    return new CliError({
      code: "NOT_FOUND",
      message,
      details,
      exitCode: EXIT_CODE.INVALID_INPUT,
      ...context,
      retryable: false,
    });
  }

  if (status === 409) {
    return new CliError({
      code: "CONFLICT",
      message,
      details,
      exitCode: EXIT_CODE.CONFLICT,
      ...context,
      retryable: false,
    });
  }

  if (status === 408 || status === 425 || status === 429) {
    return new CliError({
      code: "NETWORK_ERROR",
      message,
      details,
      exitCode: EXIT_CODE.NETWORK,
      ...context,
      retryable: true,
    });
  }

  if (status >= 500) {
    return new CliError({
      code: "API_ERROR",
      message,
      details,
      exitCode: EXIT_CODE.NETWORK,
      ...context,
      retryable: true,
    });
  }

  return new CliError({
    code: "API_ERROR",
    message,
    details,
    exitCode: EXIT_CODE.UNKNOWN,
    ...context,
    retryable: false,
  });
}

export function normalizeError(error: unknown, options?: { operation?: OperationKind }): CliError {
  if (error instanceof CliError) {
    return error;
  }

  if (isLikelyNetworkError(error)) {
    return new CliError({
      code: "NETWORK_ERROR",
      message: "Network request failed",
      details: toErrorDetails(error),
      exitCode: EXIT_CODE.NETWORK,
      retryable: true,
      operation: options?.operation,
    });
  }

  const status = getStatusCode(error);
  if (typeof status === "number") {
    return fromHttpStatus(
      status,
      `microCMS API request failed with status ${status}`,
      toErrorDetails(error),
      options,
    );
  }

  if (error instanceof Error) {
    return new CliError({
      code: "UNKNOWN_ERROR",
      message: error.message,
      details: toErrorDetails(error),
      exitCode: EXIT_CODE.UNKNOWN,
      retryable: false,
    });
  }

  return new CliError({
    code: "UNKNOWN_ERROR",
    message: "Unexpected error",
    details: { error },
    exitCode: EXIT_CODE.UNKNOWN,
    retryable: false,
  });
}

function getStatusCode(error: unknown): number | undefined {
  if (typeof error !== "object" || error === null) {
    return undefined;
  }

  const maybeStatus = (error as { status?: unknown }).status;
  if (typeof maybeStatus === "number") {
    return maybeStatus;
  }

  const responseStatus = (error as { response?: { status?: unknown } }).response?.status;
  if (typeof responseStatus === "number") {
    return responseStatus;
  }

  return undefined;
}

function toErrorDetails(error: unknown): unknown {
  if (error instanceof Error) {
    return {
      name: error.name,
      message: error.message,
    };
  }

  return error;
}
