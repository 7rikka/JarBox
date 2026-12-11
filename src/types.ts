export interface JdkConfig {
  id: string;
  name: string;
  path: string;
}

export interface Service {
  id: string;
  name: string;
  jarPath: string;
  jdkId: string;
  jvmArgs: string;
  programArgs: string;
  /** 运行时启用的 profile（dev / prod 等），空表示用包里的默认配置 */
  profile: string;
  /** 自定义日志目录，空表示用 JAR 同级的 logs 目录 */
  logDir: string;
  workDir: string;
  note: string;
  createdAt: string;
}

export interface ServiceView extends Service {
  status: "running" | "stopped";
  pid: number | null;
  startedAt: number | null;
  exitCode: number | null;
  exitedAt: number | null;
  stoppedByUser: boolean;
  adopted: boolean;
  detectedPort: number | null;
  logDir: string;
  currentLog: string;
  jarExists: boolean;
  jdkPath: string;
  jdkOk: boolean;
  cmdline: string;
}

export interface Store {
  workDir: string;
  jdks: JdkConfig[];
  services: Service[];
  autostart: boolean;
  stopOnExit: boolean;
  resumeOnStart: boolean;
  /** 导入 JAR 的方式：复制保留源文件，移动则导入后删除源文件 */
  importMode: "copy" | "move";
  /** 替换 JAR 时 bak 目录里保留的历史版本个数 */
  keepJarVersions: number;
  /** 日志按天分割：跨天自动换新文件 */
  logSplitByDay: boolean;
  /** 日志按大小分割 */
  logSplitBySize: boolean;
  /** 按大小分割的阈值（MB） */
  logSplitSizeMb: number;
  /** 界面缩放百分比：100 是标准大小 */
  uiScale: number;
  /** 打开日志查看器时默认显示多少行 */
  logDefaultLines: number;
  /** 启动时自动检查更新 */
  autoCheckUpdate: boolean;
  defaultJdk: string;
}

/** 检查更新的结果 */
export interface UpdateInfo {
  current: string;
  latest: string;
  hasUpdate: boolean;
  url: string;
  notes: string;
  publishedAt: string;
  assetName: string;
  assetUrl: string;
  sha256: string;
  size: number;
  message: string;
}

/** 下载新版本的结果 */
export interface UpdateDownload {
  path: string;
  size: number;
  sha256: string;
  verified: boolean;
}

/** 一个历史 JAR 备份 */
export interface JarBackup {
  name: string;
  path: string;
  size: number;
  /** 毫秒时间戳 */
  modified: number;
}

/** 某个服务的版本清单：当前包 + 历史备份 */
export interface JarBackups {
  currentName: string;
  currentSize: number;
  currentModified: number;
  currentExists: boolean;
  dir: string;
  keep: number;
  items: JarBackup[];
}

/** 替换 / 回滚 JAR 的结果 */
export interface ReplaceResult {
  service: ServiceView;
  backup: string;
  restarted: boolean;
  restartError: string | null;
  pruned: number;
  /** bak 里已有同一版本，这次没有新增备份 */
  deduped: boolean;
}

export interface Bootstrap {
  store: Store;
  services: ServiceView[];
  dataDir: string;
  logsRoot: string;
  version: string;
  autostartEnabled: boolean;
  autostartSkipped: boolean;
}

export interface SaveResult {
  store: Store;
  autostartWarning: string | null;
  autostartEnabled: boolean;
}

export type JarKind = "config" | "class" | "lib" | "other" | "dir";

export interface JarEntry {
  name: string;
  size: number;
  isDir: boolean;
  kind: JarKind;
}

export interface JarEntryContent {
  name: string;
  content: string;
  size: number;
  truncated: boolean;
  binary: boolean;
  encoding: string;
}

export interface LogFileInfo {
  name: string;
  path: string;
  size: number;
  modified: number;
  isCurrent: boolean;
  /** 这一段日志覆盖的起始时间（毫秒时间戳） */
  startedAt: number;
  /** 结束时间；0 表示还在写 */
  endedAt: number;
}

/** 日志排查结果：找到的文件、搜过的目录、配置里写明但还不存在的路径 */
export interface LogScan {
  files: LogFileInfo[];
  dirs: string[];
  hints: string[];
}

export interface LogCounts {
  total: number;
  error: number;
  warn: number;
  info: number;
  debug: number;
  trace: number;
}

export interface LogResult {
  file: string;
  path: string;
  size: number;
  lines: string[];
  matched: number;
  total: number;
  truncated: boolean;
  counts: LogCounts;
}

export interface ServiceStat {
  id: string;
  pid: number;
  cpu: number;
  memory: number;
  virtualMemory: number;
  uptimeMs: number;
}

export interface JavaInfo {
  ok: boolean;
  version: string;
  binary: string;
  message: string;
}
