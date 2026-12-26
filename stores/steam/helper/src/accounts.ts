// SPDX-License-Identifier: MIT
import { randomUUID } from "node:crypto";
import {
  LoginSession,
  EAuthTokenPlatformType,
  EAuthSessionGuardType,
} from "steam-session";
import { SafeError, StateStore, type Session } from "./storage";
import { requestError } from "./request-budget";
import { Consent } from "./consent";
import { SignInBudget } from "./sign-in-budget";
export interface LoginState {
  id: string;
  state: string;
  qr_url?: string;
  guards: string[];
  expires_at: number;
  error?: string;
  /** signin_rejected: the account, password or code; request_failed: the connection. */
  error_code?: string;
  /** Seconds until Steam takes another try, with rate_limited. */
  retry_after?: number;
  /** scanned: the QR was scanned; signing_in: approved, MyGS is finishing the sign-in. */
  progress?: "scanned" | "signing_in";
}
export function authenticationError(error: unknown) {
  const code = (error as any)?.eresult;
  return (
    (
      {
        5: "Steam username or password was not accepted",
        63: "Steam Guard code was not accepted",
        65: "Steam Guard code was not accepted",
        88: "Steam Guard code was not accepted",
        85: "Steam Guard code expired",
        25: "Steam is rate limiting sign-in. Try again later",
        84: "Steam is rate limiting sign-in. Try again later",
        87: "Steam is rate limiting sign-in. Try again later",
        43: "The Steam account is disabled",
        15: "Steam access was denied",
        20: "Steam is unavailable. Try again later",
      } as Record<number, string>
    )[code] || "Steam authentication failed. Retry or reconnect your account"
  );
}
/** What went wrong, for the host; an answer from Steam that is neither has no code. */
function signInFailure(error: unknown): SafeError {
  if (error instanceof SafeError) return error;
  const result = (error as any)?.eresult;
  if ([5, 15, 43, 63, 65, 85, 88].includes(result))
    return new SafeError(authenticationError(error), "signin_rejected");
  if ([25, 84, 87].includes(result))
    return new SafeError(authenticationError(error), "rate_limited");
  if (result === undefined) return requestError(error);
  return new SafeError(
    authenticationError(error),
    [10, 16, 20, 48].includes(result) ? "request_failed" : undefined,
  );
}
function fail(view: LoginState, error: unknown) {
  const failure = signInFailure(error);
  view.state = "error";
  view.error = failure.message;
  view.error_code = failure.code;
  view.retry_after = failure.retryAfterSeconds;
}
export class Accounts {
  private current?: {
    session: LoginSession;
    view: LoginState;
    timer: ReturnType<typeof setTimeout>;
    committing?: boolean;
  };
  constructor(
    private store: StateStore,
    private connect: (session: Session) => Promise<void>,
    private create = () => new LoginSession(EAuthTokenPlatformType.SteamClient),
    private cancelConnection = () => {},
  ) {}
  private expire() {
    if (
      this.current &&
      ["pending", "guard"].includes(this.current.view.state) &&
      this.current.view.progress !== "signing_in" &&
      Date.now() / 1000 >= this.current.view.expires_at
    ) {
      this.current.session.cancelLoginAttempt();
      this.current.view.state = "expired";
    }
  }
  private attempt(id: unknown) {
    this.expire();
    if (typeof id !== "string" || !this.current || this.current.view.id !== id)
      throw new SafeError("Steam login request was not found");
    return this.current;
  }
  private view(view = this.current!.view) {
    return { ...view, guards: [...view.guards] };
  }
  async start(payload: Record<string, unknown>) {
    if (!["qr", "password"].includes(String(payload.method)))
      throw new SafeError("Choose QR or password sign-in");
    if (await this.store.sessionMetadata())
      throw new SafeError(
        "Sign out before connecting a different Steam account",
      );
    await new Consent(this.store).require();
    if (this.current?.committing)
      throw new SafeError("Steam sign-in is finishing. Try again shortly");
    if (this.current) {
      this.cancelConnection();
      this.current.view.state = "cancelled";
      this.current.session.cancelLoginAttempt();
      clearTimeout(this.current.timer);
    }
    await SignInBudget.enter(this.store);
    const session = this.create();
    session.loginTimeout = 5 * 60 * 1000;
    const view: LoginState = {
      id: randomUUID(),
      state: "pending",
      guards: [],
      expires_at: Math.floor(Date.now() / 1000) + 300,
    };
    const timer = setTimeout(() => {
      if (
        this.current?.view.id === view.id &&
        ["pending", "guard"].includes(view.state)
      ) {
        session.cancelLoginAttempt();
        view.state = "expired";
      }
    }, 300_000);
    timer.unref();
    this.current = { session, view, timer };
    const active = () =>
      this.current?.view.id === view.id &&
      ["pending", "guard"].includes(view.state);
    session.on("error", (error) => {
      if (active()) {
        fail(view, error);
        clearTimeout(timer);
      }
    });
    session.on("timeout", () => {
      if (active()) view.state = "expired";
      clearTimeout(timer);
    });
    session.on("remoteInteraction", () => {
      if (active() && !view.progress) view.progress = "scanned";
    });
    session.on("authenticated", () => {
      if (!active()) return;
      clearTimeout(timer);
      view.progress = "signing_in";
      void (async () => {
        try {
          const credentials = {
            refreshToken: session.refreshToken,
            steamId: session.steamID!.getSteamID64(),
            accountName: session.accountName,
          };
          if (!credentials.refreshToken || !active()) return;
          await new Consent(this.store).bind(credentials.steamId, false);
          if (!active()) return;
          await this.connect(credentials);
          if (!active()) return;
          const attempt = this.current!;
          attempt.committing = true;
          try {
            await this.store.saveSession(credentials);
            if (!active()) {
              await this.store.clearSession();
              return;
            }
            await new Consent(this.store).bind(credentials.steamId);
            if (!active()) {
              await this.store.clearSession();
              return;
            }
            view.state = "authenticated";
          } finally {
            attempt.committing = false;
          }
        } catch (error) {
          if (active()) fail(view, error);
        }
      })();
    });
    try {
      let result;
      if (payload.method === "qr") result = await session.startWithQR();
      else {
        if (
          typeof payload.username !== "string" ||
          !payload.username.trim() ||
          typeof payload.password !== "string" ||
          !payload.password
        )
          throw new SafeError("Steam username and password are required");
        result = await session.startWithCredentials({
          accountName: payload.username,
          password: payload.password,
        });
      }
      if (active()) {
        view.guards = (result.validActions || []).map(
          (action) => EAuthSessionGuardType[action.type] || "Unknown",
        );
        if ("qrChallengeUrl" in result) view.qr_url = result.qrChallengeUrl;
        view.state = result.actionRequired ? "guard" : "pending";
      }
      return this.view(view);
    } catch (error) {
      session.cancelLoginAttempt();
      clearTimeout(timer);
      fail(view, error);
      return this.view(view);
    }
  }
  hasActiveLogin() {
    return (
      !!this.current &&
      (!!this.current.committing ||
        ["pending", "guard"].includes(this.current.view.state))
    );
  }
  async status(id: unknown) {
    this.attempt(id);
    return this.view();
  }
  async submit(id: unknown, code: unknown) {
    const attempt = this.attempt(id);
    if (!["pending", "guard"].includes(attempt.view.state))
      throw new SafeError("Steam login is no longer waiting for a code");
    if (typeof code !== "string" || !/^[A-Za-z0-9]{5,8}$/.test(code))
      throw new SafeError("Enter a valid Steam Guard code");
    try {
      await attempt.session.submitSteamGuardCode(code);
      attempt.view.error = undefined;
      return this.view(attempt.view);
    } catch (error) {
      throw signInFailure(error);
    }
  }
  async cancel(id: unknown) {
    const attempt = this.attempt(id);
    if (attempt.view.state === "authenticated")
      throw new SafeError("Sign out to disconnect this Steam account");
    this.cancelConnection();
    attempt.session.cancelLoginAttempt();
    clearTimeout(attempt.timer);
    attempt.view.state = "cancelled";
    return this.view();
  }
  close() {
    this.cancelConnection();
    if (this.current) {
      this.current.session.cancelLoginAttempt();
      clearTimeout(this.current.timer);
      this.current.view.state = "cancelled";
    }
  }
}
