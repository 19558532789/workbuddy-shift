/**
 * Wire contract for the monitor snapshot.
 *
 * Owned by the producers, not by the views:
 * - `crates/companion-core/src/hub.rs` (`Hub::snapshot`) — the desktop app's source.
 * - `collector/lib/hub.js` (`Hub#snapshot`) — the browser/SSE source, kept in parity
 *   by `scripts/qa-rust-parity.mjs`.
 *
 * Views must consume these shapes instead of re-casting payload fields locally.
 */

/** Status a producer can write onto a session. */
export type SessionStatus = 'unknown' | 'running' | 'wait' | 'done' | 'error' | 'aborted';

/** `idle`/`offline` never come from the wire; `sessionPresentation` derives them. */
export type PresentationStatus = SessionStatus | 'idle' | 'offline';

export type ConnectionState = 'connecting' | 'connected' | 'offline';

export type SourceState = 'ok' | 'partial' | 'disabled' | 'exited' | 'error';

export interface SessionStep {
  id: string;
  ts: number;
  label: string;
}

export interface PendingQuestionOption {
  label: string;
  description: string;
}

/** Normalized by `questionDetails()` in `collector/lib/codex.js`. */
export interface PendingQuestion {
  text: string;
  header: string;
  options: PendingQuestionOption[];
}

/**
 * What a pending request is waiting for:
 * - `permission` — a tool gate (the client's own allow/deny dialog). The rail
 *   only reports it; it never decides.
 * - `question` — the agent asked the user something.
 *
 * The rail renders both as "needs the user" but must not word them the same
 * way: the user has to look in a different place for each.
 */
export type PendingKind = 'permission' | 'question';

export interface PendingRequest {
  id: string;
  tool?: string;
  text: string;
  questions: PendingQuestion[];
  ts: number;
  /** Inferred by `hub.rs` (`pending_kind`) when a producer does not stamp it. */
  kind?: PendingKind;
  /**
   * A permission gate stays hidden until this timestamp: the client may still
   * auto-approve it (2.5s grace, `PERMISSION_GRACE_MS`). Absent on questions.
   */
  graceUntil?: number;
  /** Async Codex questions only; omitted for every other wait. */
  optional?: true;
}

export interface Session {
  id: string;
  source: string;
  sessionId: string;
  cwd: string;
  title: string;
  roundId: string;
  startedAt: number;
  updatedAt: number;
  status: SessionStatus;
  steps: SessionStep[];
  pending: PendingRequest[];
  tokens: number | null;
  endedAt: number | null;

  // Present only once an adapter has observed them.
  folderId?: string | number;
  agentType?: string;
  /**
   * Which application the hook reported: `"vscode"` for the CodeBuddy VS Code
   * plugin, `"codebuddy-ide"` for the IDE. Absent on older sessions and on any
   * unknown host, both of which stay IDE hosts.
   */
  hostKind?: string;
  /** Display name of an imported `custom:<id>` source, taken from its template. */
  sourceLabel?: string;
  webPort?: number;
  permissionChecks?: {id: string; ts: number}[];
  /** Set when a host process exited; absent after a new round starts. */
  endedBy?: string;
  /** Written by the Codex read-state watcher, not by the hub ingest path. */
  viewedRoundId?: string | null;
  /** Set only on Codex sessions restored from the native bounded state file. */
  recovered?: boolean;
  /**
   * `false` when the adapter has **positively established** that the host app cannot
   * open this conversation any more — for WorkBuddy that means its row is gone from the
   * client's own `sessions` table (or only a `deleted_at`-stamped row is left), so
   * `workbuddy://chat/<id>` would land on an empty "暂无对话记录" page.
   *
   * Absent (or `true`) means "optimistic": a failed/unavailable lookup must never write
   * `false`, otherwise a freshly created session would lose its link. Older snapshots
   * simply omit it, which keeps the pre-existing behaviour.
   */
  openable?: boolean;

  // Added by the snapshot projection.
  project: string;
  stale: boolean;
  elapsed: number;
  progress: null;
}

export type SnapshotEventKind = 'wait' | 'done' | 'error';

export interface SnapshotEvent {
  id: string;
  sessionId: string;
  roundId: string;
  kind: SnapshotEventKind;
  ts: number;
  /** True for replay before the first ready poll, or for backfilled pending requests. */
  historical: boolean;
  title: string;
}

export interface SourceHealth {
  state: SourceState;
  detail: string;
  checkedAt: number;
  /** Producers spread adapter-specific extras over these three fields. */
  [extra: string]: unknown;
}

export interface Snapshot {
  version: 1;
  ready: boolean;
  ts: number;
  sources: Record<string, SourceHealth>;
  sessions: Session[];
  events: SnapshotEvent[];
}

/** `createNotificationTracker` decorates a fresh event with the time it was first seen. */
export interface MonitorAlert extends SnapshotEvent {
  receivedAt: number;
}

/** Healthy enough to trust a session's terminal state. */
export function isHealthySource(health: SourceHealth | undefined): boolean {
  return health?.state === 'ok' || health?.state === 'partial';
}
