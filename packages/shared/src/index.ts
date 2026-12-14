// Top-level barrel for `@huxflux/shared`. This is the ONE barrel that
// survives the per-domain-barrel removal: it re-exports symbols directly
// from each domain's top-level files. There is no `domains/<x>/index.ts`.
//
// Consumers import from `@huxflux/shared` only — never from internal paths.
// This file is the contract.

// ── Cross-cutting infrastructure ─────────────────────────────────────────────
export { configureStorage, getStorage } from "./storage.js"
export type { StorageAdapter } from "./storage.js"

export { parseUnifiedDiff, tokenize } from "./diff.js"
export type { DiffLine, DiffLineType, DiffToken } from "./diff.js"

export {
  connectBackgroundServer,
  useAgentEvents,
  useWsConnected,
  clientWs,
  clientEventSchema,
  subscribeEventSchema,
  unsubscribeEventSchema,
} from "./ws.js"
export type { ServerEvent, ClientEvent } from "./ws.js"

// ── Composed api object ──────────────────────────────────────────────────────
export { api, getApiBase } from "./api.js"

// ── Centralized TanStack Query keys ──────────────────────────────────────────
export { queryKeys } from "./queryKeys.js"

// ── React Query wrapper hooks ────────────────────────────────────────────────
// Use these everywhere instead of raw `useQuery` / `useMutation` so server-
// event reactions and post-mutation invalidations stay declarative.
export { useHuxfluxQuery } from "./useHuxfluxQuery.js"
export type {
  UseHuxfluxQueryOptions,
  EventHandlers,
  EventHandler,
  ReactiveQueryHelpers,
} from "./useHuxfluxQuery.js"
export { useHuxfluxMutation } from "./useHuxfluxMutation.js"
export type { UseHuxfluxMutationOptions } from "./useHuxfluxMutation.js"

// ── HTTP error shape (shared with the server) ────────────────────────────────
export { HuxfluxApiError, apiErrorSchema } from "./error.js"
export type { ApiError } from "./error.js"

// ── agents ───────────────────────────────────────────────────────────────────
export { agentsApi } from "./domains/agents/agents.api.js"
export { useAgent, configureAgentErrorHandler } from "./domains/agents/hooks/useAgent.js"
export type { PendingApprovalState } from "./domains/agents/hooks/useAgentPendingApproval.js"
export { useAgents, markAgentDeleted } from "./domains/agents/hooks/useAgents.js"
export { isAgentStreaming } from "./domains/agents/agents.state.js"
export {
  MAX_ATTACHMENT_BYTES,
  buildAttachedFilesBlock,
  parseAttachedFiles,
  isImageAttachment,
  attachmentUrl,
  formatBytes,
  checkAttachmentSize,
  describeUploadError,
} from "./domains/agents/attachments.js"
export type { AttachedFile, ParsedUserContent } from "./domains/agents/attachments.js"
export { MAX_SHARED_FILE_BYTES, sharedFileUrl } from "./domains/agents/sharedFiles.js"
export { derivePaneAnchor, resolvePaneAnchor } from "./domains/agents/paneAnchor.js"
export type { PaneAnchor, PaneDirection, PaneRect, PaneSite } from "./domains/agents/paneAnchor.js"
export {
  statusConfig,
  statusOrder,
  agentSchema,
  agentSummarySchema,
  agentStatusSchema,
  messageSchema,
  sharedFileSchema,
  toolCallSchema,
  fileChangeSchema,
  slashCommandSchema,
  workspaceStatsSchema,
  fileTreeNodeSchema,
  terminalTabSchema,
  agentPortEntrySchema,
  agentFileDiffSchema,
  systemSshInfoSchema,
  createAgentBodySchema,
  updateAgentBodySchema,
  sendMessageBodySchema,
  switchBranchBodySchema,
  renameBranchBodySchema,
  generateTitleBodySchema,
  answerBodySchema,
  approveBodySchema,
  askQuestionEntrySchema,
  agentPendingQuestionSchema,
  agentPendingApprovalSchema,
  backgroundTaskSchema,
  backgroundStateSchema,
  taskListItemSchema,
  taskListStateSchema,
  saveFileContentBodySchema,
  openInBodySchema,
  uploadFileBodySchema,
  terminalTabUpdateBodySchema,
  CLEAR_COMMAND,
} from "./domains/agents/agents.types.js"
export type {
  Agent,
  AgentSummary,
  AgentStatus,
  Message,
  SharedFile,
  ToolCall,
  SubagentStatus,
  SubagentUpdate,
  FileChange,
  SlashCommand,
  WorkspaceStats,
  FileTreeNode,
  TerminalTab,
  AgentPortEntry,
  BackgroundTask,
  BackgroundState,
  TaskListItem,
  TaskListState,
  AgentFileDiff,
  SystemSshInfo,
  CreateAgentBody,
  UpdateAgentBody,
  SendMessageBody,
  SwitchBranchBody,
  RenameBranchBody,
  GenerateTitleBody,
  AnswerBody,
  ApproveBody,
  PendingApproval,
  AskQuestionEntry,
  AgentPendingQuestion,
  AgentPendingApproval,
  SaveFileContentBody,
  OpenInBody,
  UploadFileBody,
  TerminalTabUpdateBody,
  AgentsServerEvent,
} from "./domains/agents/agents.types.js"

export { permissionModeSchema, PERMISSION_MODE_LABELS, readPermissionModes } from "./domains/agents/permissionModes.js"
export type { PermissionMode } from "./domains/agents/permissionModes.js"
export { isAgentTool, isToolCallRunning, subagentResultText } from "./domains/agents/subagents.js"
export { joinMultiSelectAnswer, buildQuestionAnswer, parseAskAnswers, MULTI_SELECT_SEPARATOR } from "./domains/agents/askAnswers.js"
export type { QuestionDraft } from "./domains/agents/askAnswers.js"

// ── settings ─────────────────────────────────────────────────────────────────
export { settingsApi } from "./domains/settings/settings.api.js"
export { waitForServerUpdate } from "./domains/settings/waitForServerUpdate.js"
export { isNewerVersion } from "./domains/settings/versionCompare.js"
export { androidApkAssetName, selectAndroidRelease } from "./domains/settings/androidUpdate.js"
export type { AndroidRelease, GithubRelease, GithubReleaseAsset } from "./domains/settings/androidUpdate.js"
export type { ServerUpdateOutcome, WaitForServerUpdateOptions } from "./domains/settings/waitForServerUpdate.js"
export { settingsSchema, settingsDefaults } from "./domains/settings/settings.schema.js"
export type { SettingDef, SettingsSection, HuxfluxSettings } from "./domains/settings/settings.schema.js"
export {
  huxfluxSettingsSchema,
  partialHuxfluxSettingsSchema,
  providerInfoSchema,
  modelCapabilitiesSchema,
  providerModelSchema,
  serverConfigSchema,
  serverVersionInfoSchema,
  updateResultSchema,
  androidUpdateInfoSchema,
  feedbackRequestSchema,
  feedbackResponseSchema,
  githubStatusSchema,
} from "./domains/settings/settings.types.js"
export type {
  ProviderModel as SharedProviderModel,
  ProviderInfo,
  ServerConfig,
  ServerVersionInfo,
  UpdateResult,
  AndroidUpdateInfo,
  FeedbackRequest,
  FeedbackResponse,
  GitHubStatus,
} from "./domains/settings/settings.types.js"

// ── repos ────────────────────────────────────────────────────────────────────
export { reposApi } from "./domains/repos/repos.api.js"
export { useRepos } from "./domains/repos/repos.hooks.js"
export {
  repoSchema,
  createRepoBodySchema,
  updateRepoBodySchema,
  cloneRepoBodySchema,
  quickStartRepoBodySchema,
  fsRepoEntrySchema,
  fsBrowseResponseSchema,
  defaultBranchResponseSchema,
} from "./domains/repos/repos.types.js"
export type {
  Repo,
  CreateRepoBody,
  UpdateRepoBody,
  CloneRepoBody,
  QuickStartRepoBody,
  FsRepoEntry,
  FsBrowseResponse,
  DefaultBranchResponse,
} from "./domains/repos/repos.types.js"

// ── pull-requests ────────────────────────────────────────────────────────────
export { prsApi } from "./domains/pull-requests/pull-requests.api.js"
export {
  prStatusSchema,
  prReviewSchema,
  prReviewStateSchema,
  prCheckSchema,
  prCheckStatusSchema,
  prCheckConclusionSchema,
  prCommentSchema,
  prThreadSchema,
  prIssueCommentSchema,
  prDetailsSchema,
  openPRSchema,
  openPRWithRepoSchema,
  prFileSchema,
  prFileStatusSchema,
  prFileDiffSchema,
  codeLineSchema,
  reviewCommentSchema,
  pullRequestSchema,
  mergeMethodSchema,
  createPRBodySchema,
  mergePRBodySchema,
  replyToPRCommentBodySchema,
  singlePRCommentBodySchema,
  submitPRReviewBodySchema,
} from "./domains/pull-requests/pull-requests.types.js"
export type {
  PRStatus,
  PRReview,
  PRReviewState,
  PRCheck,
  PRCheckStatus,
  PRCheckConclusion,
  PRComment,
  PRThread,
  PRIssueComment,
  PRDetails,
  OpenPR,
  PRFile,
  PRFileStatus,
  CodeLine,
  ReviewComment,
  PullRequest,
  OpenPRWithRepo,
  PRFileDiff,
  MergeMethod,
  CreatePRBody,
  MergePRBody,
  ReplyToPRCommentBody,
  SinglePRCommentBody,
  SubmitPRReviewBody,
} from "./domains/pull-requests/pull-requests.types.js"

// ── tasks ────────────────────────────────────────────────────────────────────
export { tasksApi } from "./domains/tasks/tasks.api.js"
export {
  taskItemSchema,
  taskStatusSchema,
  taskCommentSchema,
  taskCommentRoleSchema,
  taskAgentSchema,
  taskAgentCIStatusSchema,
  createTaskBodySchema,
  updateTaskBodySchema,
  linkTaskAgentBodySchema,
  addTaskCommentBodySchema,
  syncTasksBodySchema,
  transitionTaskBodySchema,
  refineTaskBodySchema,
  addTaskDependencyBodySchema,
} from "./domains/tasks/tasks.types.js"
export type {
  TaskStatus,
  TaskComment,
  TaskCommentRole,
  TaskAgent,
  TaskAgentCIStatus,
  TaskItem,
  TasksServerEvent,
  CreateTaskBody,
  UpdateTaskBody,
  LinkTaskAgentBody,
  AddTaskCommentBody,
  SyncTasksBody,
  TransitionTaskBody,
  RefineTaskBody,
  AddTaskDependencyBody,
} from "./domains/tasks/tasks.types.js"

// ── servers ──────────────────────────────────────────────────────────────────
export {
  getServers,
  addServer,
  updateServer,
  removeServer,
  getActiveServerId,
  setActiveServerId,
  getActiveServer,
  parseConnectionString,
  normalizeServerUrl,
  isProxiedServer,
  proxyOriginOf,
  serverAuthHeaders,
  serverWsUrl,
  serverAuthedUrl,
  subscribeServers,
  getServersSnapshot,
  parseServersSnapshot,
  notifyServersChanged,
} from "./domains/servers/servers.store.js"
export { useServerStatus, useServerConfig, useServersStore, useActiveServer, useServerAttention } from "./domains/servers/servers.hooks.js"
export type { ServersStoreState } from "./domains/servers/servers.hooks.js"
export { useIconGeneratorServers, generateServerIconOn } from "./domains/server-icon/server-icon.hooks.js"
export { serverIconCapabilitiesSchema, generateServerIconBodySchema, generateServerIconResponseSchema } from "./domains/server-icon/server-icon.types.js"
export type { ServerIconCapabilities, GenerateServerIconBody, GenerateServerIconResponse } from "./domains/server-icon/server-icon.types.js"
export { huxfluxServerSchema, serverStatusSchema, serverAttentionSchema, attentionItemSchema, attentionReasonSchema } from "./domains/servers/servers.types.js"
export type { HuxfluxServer, ServerStatus, ServerAttention, AttentionItem, AttentionReason } from "./domains/servers/servers.types.js"

// ── proxy (tunnel wire protocol) ─────────────────────────────────────────────
// Also available via the `@huxflux/shared/proxy` subpath, which Node consumers
// (the proxy app, the server connector) prefer so bundling doesn't pull the
// React-dependent parts of this barrel.
export {
  encodeFrame, decodeFrame, tunnelFrameHeaderSchema, TUNNEL_PATH, SERVER_PREFIX,
  OAUTH_PATHS, PROXY_AUTH_HEADER, PROXY_TOKEN_QUERY, PROXY_SERVERS_PATH,
  proxyAuthStartSchema, proxyTokenSchema, proxyTokenErrorSchema,
  proxyServerInfoSchema, proxyServersResponseSchema,
} from "./domains/proxy/frame.js"
export type {
  TunnelFrame, TunnelFrameHeader, StreamId,
  ProxyAuthStart, ProxyToken, ProxyTokenError, ProxyServerInfo,
} from "./domains/proxy/frame.js"
export {
  startProxyAuth, pollProxyToken, refreshProxyToken, runProxyAuthFlow, fetchProxyServers,
} from "./domains/proxy/proxyAuth.js"
export type { PollResult } from "./domains/proxy/proxyAuth.js"

// ── wrapped ──────────────────────────────────────────────────────────────────
export { wrappedApi } from "./domains/wrapped/wrapped.api.js"
export { wrappedSummarySchema } from "./domains/wrapped/wrapped.types.js"
export type { WrappedSummary } from "./domains/wrapped/wrapped.types.js"

// ── claude-usage ──────────────────────────────────────────────────────────────
export { claudeUsageApi } from "./domains/claude-usage/claude-usage.api.js"
export { claudeUsageSchema, claudeUsageWindowSchema, claudeUsageSpendSchema, claudeUsageSpendDeltasSchema, claudeUsageReasonSchema } from "./domains/claude-usage/claude-usage.types.js"
export type { ClaudeUsage, ClaudeUsageWindow, ClaudeUsageSpend, ClaudeUsageSpendDeltas, ClaudeUsageReason } from "./domains/claude-usage/claude-usage.types.js"

// ── automations ──────────────────────────────────────────────────────────────
export { automationsApi } from "./domains/automations/automations.api.js"
export {
  automationSchema,
  automationStatusSchema,
  automationStepSchema,
  automationStepTypeSchema,
  automationRunSchema,
  automationRunStatusSchema,
  automationSkillSchema,
  createAutomationBodySchema,
  updateAutomationBodySchema,
  replyToAutomationBuilderBodySchema,
} from "./domains/automations/automations.types.js"
export type {
  Automation,
  AutomationStep,
  AutomationStepType,
  AutomationRun,
  AutomationRunStatus,
  AutomationSkill,
  AutomationStatus,
  CreateAutomationBody,
  UpdateAutomationBody,
  ReplyToAutomationBuilderBody,
} from "./domains/automations/automations.types.js"

export { codexUsageApi } from "./domains/codex-usage/codex-usage.api.js"
export { codexUsageSchema, type CodexUsage } from "./domains/codex-usage/codex-usage.types.js"

// ── headroom ──────────────────────────────────────────────────────────────────
export { headroomApi } from "./domains/headroom/headroom.api.js"
export {
  headroomStatusSchema,
  headroomAgentStatsSchema,
  headroomInstallStateSchema,
  type HeadroomStatus,
  type HeadroomInstallState,
  type HeadroomAgentStats,
  type HeadroomAgentSavings,
  type HeadroomProxyCache,
} from "./domains/headroom/headroom.types.js"

// ── file-changes ──────────────────────────────────────────────────────────────
export {
  buildChangedFileTree,
  flattenChangedTree,
  orderChangedFiles,
  matchPath,
  fuzzyFilterPaths,
  groupSearchMatches,
  ancestorDirs,
  buildLineCommentsBlock,
  type ChangedTreeNode,
  type ChangedFileNode,
  type ChangedDirNode,
  type TreeRow,
  type PathMatch,
  type SearchMatchGroup,
} from "./domains/file-changes/file-changes.state.js"
export {
  diffBaseSchema,
  directoryEntrySchema,
  fileSearchMatchSchema,
  fileReadResultSchema,
  type DiffBase,
  type DirectoryEntry,
  type FileSearchMatch,
  type FileReadResult,
} from "./domains/file-changes/file-changes.types.js"
export { getMediaType, type MediaKind, type MediaType } from "./domains/file-changes/mediaType.js"

// ── whats-new ────────────────────────────────────────────────────────────────
export { selectUnseenNotes, sortNewestFirst } from "./domains/whats-new/selectUnseenNotes.js"
export type { WhatsNewNote, WhatsNewScreenshot, UnseenNotesResult } from "./domains/whats-new/whats-new.types.js"
