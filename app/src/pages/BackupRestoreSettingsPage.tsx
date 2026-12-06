import { useEffect, useRef, useState } from 'react';
import { CheckCircle2, Cloud, Download, ExternalLink, FolderSync, RefreshCw, Smartphone, Upload } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { Select } from '@/components/Select';
import { config } from '@/config';
import { desktop } from '@/desktop';
import { useYtAuth } from '@/extension/useYtAuth';
import { Toggle } from './IntegrationSettings';
import { settingsUi } from './settingsStyles';

type DriveState = Awaited<ReturnType<NonNullable<NonNullable<typeof desktop>['drive']>['state']>>;

const CADENCES = [
  { value: 'DAILY', label: 'Daily (Recommended)' },
  { value: 'WEEKLY', label: 'Weekly' },
  { value: 'MONTHLY', label: 'Monthly' },
  { value: 'OFF', label: 'Manual only' },
];

const SCOPE_MODES = [
  { value: 'drivefile', label: 'Visible Drive Folder (Recommended)' },
  { value: 'appdata', label: 'Hidden App Folder (Shared Cloud Project)' },
];

const GCP_URLS = {
  apiLibrary: 'https://console.cloud.google.com/apis/library',
  driveApi: 'https://console.cloud.google.com/apis/library/drive.googleapis.com',
  consentScreen: 'https://console.cloud.google.com/apis/credentials/consent',
  oauthClient: 'https://console.cloud.google.com/apis/credentials/oauthclient',
} as const;

export default function BackupRestoreSettingsPage() {
  const ytAuth = useYtAuth();
  const [driveState, setDriveState] = useState<DriveState | null>(null);
  const [progress, setProgress] = useState<{ step: string; device?: string; done?: number; total?: number } | null>(
    null,
  );
  const [syncing, setSyncing] = useState(false);
  const [showDriveSetup, setShowDriveSetup] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const [deviceName, setDeviceName] = useState('');
  const [customClientId, setCustomClientId] = useState('');
  const [customClientSecret, setCustomClientSecret] = useState('');
  const [scopeMode, setScopeMode] = useState('drivefile');

  const [syncFolders, setSyncFolders] = useState<string[]>([]);
  const [selectedFolder, setSelectedFolder] = useState('');
  const [folderSyncing, setFolderSyncing] = useState(false);
  const [fullHistoryForPhone, setFullHistoryForPhone] = useState(false);

  const restoreFileRef = useRef<HTMLInputElement>(null);
  const phoneFileRef = useRef<HTMLInputElement>(null);

  const applyState = (st: DriveState) => {
    setDriveState(st);
    setDeviceName(st.config.deviceName ?? '');
    if (st.config.customClientId) setCustomClientId(st.config.customClientId);
    if (st.config.scopeMode) setScopeMode(st.config.scopeMode);
    if (st.config.syncFolder) setSelectedFolder(st.config.syncFolder);
  };

  const refresh = async () => {
    const drive = desktop?.drive;
    if (!drive) return;
    try {
      const [st, detected] = await Promise.all([
        drive.state(),
        desktop?.replay?.detectSyncFolders?.().catch(() => [] as string[]) ?? Promise.resolve([] as string[]),
      ]);
      applyState(st);
      if (detected.length > 0) {
        setSyncFolders(detected);
        if (!st.config.syncFolder) {
          setSelectedFolder((prev) => prev || detected[0]!);
        }
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  useEffect(() => {
    void refresh();
    const drive = desktop?.drive;
    if (!drive) return;
    const unsubState = drive.onStateChange((raw) => {
      applyState(raw as DriveState);
    });
    const unsubProgress = drive.onProgress((p) => {
      setProgress(p.step === 'idle' ? null : p);
    });
    return () => {
      unsubState();
      unsubProgress();
    };
  }, []);

  const saveOptions = async (patch?: {
    scopeMode?: string;
    syncFolder?: string;
    frequency?: string;
    includePeerStats?: boolean;
  }) => {
    const drive = desktop?.drive;
    if (!drive) return;
    await drive.setOptions({
      frequency: patch?.frequency,
      deviceName: deviceName.trim() || undefined,
      customClientId: customClientId.trim() || undefined,
      customClientSecret: customClientSecret.trim() || undefined,
      scopeMode: patch?.scopeMode ?? scopeMode,
      syncFolder: patch?.syncFolder,
      includePeerStats: patch?.includePeerStats,
    });
  };

  const handleConnect = async () => {
    const drive = desktop?.drive;
    if (!drive) return;
    setError(null);
    setMessage(null);

    if (customClientId.trim()) {
      await saveOptions();
    }

    const latest = (await drive.state()) as DriveState;
    if (!latest.hasOAuthClient) {
      setShowDriveSetup(true);
      return;
    }

    try {
      await drive.connect();
      setShowDriveSetup(false);
      await refresh();
      setMessage('Connected Gmail! This PC’s listening stats are backed up to your Google Drive.');
    } catch (e) {
      setShowDriveSetup(true);
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleDisconnect = async () => {
    const drive = desktop?.drive;
    if (!drive) return;
    setError(null);
    setMessage(null);
    try {
      await drive.disconnect();
      await refresh();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleSyncNow = async () => {
    const drive = desktop?.drive;
    if (!drive) return;
    setError(null);
    setMessage(null);
    setSyncing(true);
    try {
      await drive.syncNow(true);
      await refresh();
      setMessage('Backed up this PC’s listening stats to your Gmail Google Drive.');
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setSyncing(false);
      setProgress(null);
    }
  };

  const triggerJsonDownload = (jsonText: string, fileName: string) => {
    const blob = new Blob([jsonText], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = fileName;
    a.click();
    URL.revokeObjectURL(url);
  };

  const handleSyncPhoneInFolder = async () => {
    const replay = desktop?.replay;
    const target = selectedFolder.trim();
    if (!replay?.syncPhoneInFolder || !target) return;
    setError(null);
    setMessage(null);
    setFolderSyncing(true);
    try {
      const res = await replay.syncPhoneInFolder({
        folderPath: target,
        fullHistory: fullHistoryForPhone,
      });
      await refresh();
      setFullHistoryForPhone(false);
      setMessage(
        res.savedPath
          ? `Updated! Added ${res.addedMinutes} PC minute(s) across ${res.mergedMonths} month(s) -> saved ${res.fileName}. Import it on Android BitChord.`
          : `Added ${res.addedMinutes} PC minute(s) into ${res.fileName}.`,
      );
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setFolderSyncing(false);
    }
  };

  const handleMergePhoneFile = async (file: File | undefined) => {
    const replay = desktop?.replay;
    if (!file || !replay?.mergePcIntoPhone) return;
    setError(null);
    setMessage(null);
    setFolderSyncing(true);
    try {
      const jsonText = await file.text();
      const res = await replay.mergePcIntoPhone({
        jsonText,
        fullHistory: fullHistoryForPhone,
        saveToFolder: selectedFolder.trim() || undefined,
      });
      if (!res.savedPath) {
        triggerJsonDownload(res.jsonText, res.fileName);
      }
      await refresh();
      setFullHistoryForPhone(false);
      setMessage(
        res.savedPath
          ? `Ready for phone! Added ${res.addedMinutes} PC minute(s) -> saved to ${res.savedPath}. Import it in BitChord Android.`
          : `Ready for phone! Added ${res.addedMinutes} PC minute(s) -> downloaded ${res.fileName}. Import it in BitChord Android.`,
      );
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setFolderSyncing(false);
      if (phoneFileRef.current) phoneFileRef.current.value = '';
    }
  };

  const handleExport = async () => {
    const replay = desktop?.replay;
    if (!replay) return;
    setError(null);
    try {
      const jsonText = await replay.exportBackup();
      triggerJsonDownload(jsonText, `bitchord-backup-${new Date().toISOString().slice(0, 10)}.json`);
      setMessage('Exported PC-only BitChord backup (.json).');
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const handleImportFile = async (file: File | undefined) => {
    const replay = desktop?.replay;
    if (!file || !replay) return;
    setError(null);
    setMessage(null);
    try {
      const jsonText = await file.text();
      const res = await replay.importBackup(jsonText);
      await refresh();
      setMessage(`Restored ${res.months} month(s) from ${res.from || 'backup'} onto this PC.`);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      if (restoreFileRef.current) restoreFileRef.current.value = '';
    }
  };

  const openExternal = (url: string) => {
    if (desktop?.openExternal) void desktop.openExternal(url);
    else window.open(url, '_blank', 'noopener,noreferrer');
  };

  const driveConnected = Boolean(driveState?.config.account && !driveState.config.needsSignIn);
  const ytEmail = ytAuth.state === 'ready' ? ytAuth.auth.accounts[0]?.email ?? null : null;
  const linkedEmail = driveState?.config.account || driveState?.config.linkedEmail || ytEmail || null;

  return (
    <div className={settingsUi.centered}>
      <PageHeader title="Backup and Restore" back fallback="/settings" />
      <div className={settingsUi.body}>
        {!config.desktop || !desktop?.replay || !desktop?.drive ? (
          <section className={settingsUi.group}>
            <div className={settingsUi.integrationPlain}>
              <span className={settingsUi.integrationName}>Backup and restore requires the BitChord Desktop app.</span>
            </div>
          </section>
        ) : (
          <>
            {message && (
              <div className="mb-4 rounded-[12px] bg-green/15 px-4 py-2.5 type-body text-green ring-1 ring-green/30">
                {message}
              </div>
            )}
            {(error || driveState?.config.lastError) && (
              <div className="mb-4 rounded-[12px] bg-red/15 px-4 py-2.5 type-body text-red ring-1 ring-red/30">
                {error || driveState?.config.lastError}
              </div>
            )}

            {/* 1. Google Drive PC Backup */}
            <h2 className={settingsUi.sectionHeaderFirst}>Gmail Google Drive Backup (PC Stats)</h2>
            <section className={settingsUi.group}>
              <div className={settingsUi.integration}>
                <Cloud size={20} className={driveConnected ? 'text-green' : 'text-secondary'} />
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5">
                    <span className={settingsUi.integrationName}>
                      {driveConnected
                        ? linkedEmail || 'Google Drive Connected'
                        : linkedEmail
                          ? `Gmail Ready: ${linkedEmail}`
                          : 'Google Drive Backup'}
                    </span>
                    {driveConnected && <CheckCircle2 size={14} className="text-green flex-none" />}
                  </div>
                  <div className={settingsUi.rowDetail}>
                    {driveConnected
                      ? driveState?.config.lastSyncAt
                        ? `Last backed up ${new Date(driveState.config.lastSyncAt).toLocaleString()} · Desktop Replay shows PC stats only`
                        : 'Connected — This PC’s Replay stats are backed up to your Gmail'
                      : 'Store this PC’s Replay listening stats on your Gmail account automatically.'}
                  </div>
                </div>
                {driveConnected ? (
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      disabled={syncing}
                      onClick={() => void handleSyncNow()}
                      className={settingsUi.inlineButton}
                    >
                      <span className="inline-flex items-center gap-1.5">
                        <RefreshCw size={13} className={syncing ? 'animate-spin' : ''} />
                        {syncing ? 'Backing up…' : 'Back Up Now'}
                      </span>
                    </button>
                    <button type="button" onClick={() => void handleDisconnect()} className={settingsUi.inlineButton}>
                      Disconnect
                    </button>
                  </div>
                ) : (
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => setShowDriveSetup((v) => !v)}
                      className={settingsUi.inlineButton}
                    >
                      {showDriveSetup ? 'Hide Steps' : 'Setup Guide'}
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleConnect()}
                      className="rounded-[12px] bg-key px-3.5 py-[6px] type-callout-emphasized text-white transition-[transform,filter] duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] hover:brightness-110 active:scale-[0.97]"
                    >
                      Connect Gmail
                    </button>
                  </div>
                )}
              </div>

              {showDriveSetup && !driveConnected && (
                <div className="border-t border-white/10 bg-black/20 px-4 py-4">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="type-body-emphasized text-primary">
                      Step-by-Step Google Drive API Connection Guide
                    </span>
                    <button
                      type="button"
                      onClick={() => openExternal(GCP_URLS.apiLibrary)}
                      className="inline-flex items-center gap-1 rounded-[10px] bg-quaternary px-2.5 py-1 type-callout-emphasized text-primary transition-[transform,filter] duration-200 hover:brightness-120 active:scale-[0.97]"
                    >
                      <span>Open Google API Store</span>
                      <ExternalLink size={12} />
                    </button>
                  </div>
                  <ol className={settingsUi.steps}>
                    <li>
                      <strong>Enable Google Drive API:</strong> Open the Google Cloud{' '}
                      <button
                        type="button"
                        onClick={() => openExternal(GCP_URLS.apiLibrary)}
                        className="underline text-key hover:brightness-110"
                      >
                        API Library (Store)
                      </button>{' '}
                      (or go straight to{' '}
                      <button
                        type="button"
                        onClick={() => openExternal(GCP_URLS.driveApi)}
                        className="underline text-key hover:brightness-110"
                      >
                        Google Drive API
                      </button>
                      ), select or create a project, search <strong>Google Drive API</strong>, and click{' '}
                      <strong>Enable</strong>.
                    </li>
                    <li>
                      <strong>Add Your Gmail as Test User:</strong> Open{' '}
                      <button
                        type="button"
                        onClick={() => openExternal(GCP_URLS.consentScreen)}
                        className="underline text-key hover:brightness-110"
                      >
                        OAuth Consent Screen
                      </button>
                      , choose <strong>External</strong>, enter an app name and your Gmail, then add that same Gmail
                      under <strong>Audience / Test users → + Add users</strong> so Google allows sign-in.
                    </li>
                    <li>
                      <strong>Create Desktop Client ID:</strong> Open{' '}
                      <button
                        type="button"
                        onClick={() => openExternal(GCP_URLS.oauthClient)}
                        className="underline text-key hover:brightness-110"
                      >
                        Create OAuth Client ID
                      </button>
                      , set Application type to <strong>Desktop app</strong>, click <strong>Create</strong>, and copy both
                      the <strong>Client ID</strong> and <strong>Client secret</strong>.
                    </li>
                    <li>
                      <strong>Connect Below:</strong> Paste both values below and click{' '}
                      <strong>Save &amp; Connect in Browser</strong>. Note: your own Google Cloud Project writes backups to
                      your Drive; only a Client ID from the exact project compiled into your Android APK can read
                      Android’s hidden app folder (otherwise use <strong>Option 2 · Cloud Folder Sync</strong> below to
                      merge official APK backups automatically every day).
                    </li>
                  </ol>
                  <div className="mt-3 flex flex-wrap items-center gap-2">
                    <input
                      type="text"
                      className={`${settingsUi.input} flex-1 min-w-[220px]`}
                      value={customClientId}
                      placeholder="Desktop Client ID (...apps.googleusercontent.com)"
                      onChange={(e) => setCustomClientId(e.currentTarget.value)}
                    />
                    <input
                      type="password"
                      className={`${settingsUi.input} w-[180px]`}
                      value={customClientSecret}
                      placeholder="Client Secret (GOCSPX-...)"
                      onChange={(e) => setCustomClientSecret(e.currentTarget.value)}
                    />
                    <button
                      type="button"
                      disabled={!customClientId.trim()}
                      onClick={() => void handleConnect()}
                      className="rounded-[12px] bg-key px-3.5 py-[6px] type-callout-emphasized text-white transition-[transform,filter] duration-200 hover:brightness-110 active:scale-[0.97] disabled:opacity-40"
                    >
                      Save &amp; Connect in Browser
                    </button>
                  </div>
                </div>
              )}

              {progress && (
                <div className={settingsUi.row}>
                  <span className={settingsUi.rowLabel}>
                    {progress.step}
                    {progress.device ? ` · ${progress.device}` : ''}
                    {typeof progress.done === 'number' && typeof progress.total === 'number'
                      ? ` (${progress.done}/${progress.total})`
                      : ''}
                  </span>
                </div>
              )}

              <label className={settingsUi.controlRow}>
                <span className={settingsUi.rowLabel}>Auto-sync schedule</span>
                <Select
                  label="Auto-sync schedule"
                  value={driveState?.config.frequency ?? 'DAILY'}
                  options={CADENCES}
                  onChange={(frequency) => {
                    void saveOptions({ frequency }).then(() => refresh());
                  }}
                />
              </label>

              {(showDriveSetup || driveState?.hasOAuthClient) && (
                <label className={settingsUi.controlRow}>
                  <span className={settingsUi.rowLabel}>Drive storage folder</span>
                  <Select
                    label="Drive storage folder"
                    value={scopeMode}
                    options={SCOPE_MODES}
                    onChange={(nextScope) => {
                      setScopeMode(nextScope);
                      void saveOptions({ scopeMode: nextScope }).then(() => refresh());
                    }}
                  />
                </label>
              )}

              <div className={settingsUi.controlRow}>
                <span className={settingsUi.rowLabel}>This PC name</span>
                <input
                  type="text"
                  className={settingsUi.input}
                  value={deviceName}
                  placeholder={
                    desktop?.platform === 'darwin'
                      ? 'Mac'
                      : desktop?.platform === 'linux'
                        ? 'Linux PC'
                        : 'Windows PC'
                  }
                  onChange={(e) => setDeviceName(e.currentTarget.value)}
                  onBlur={() => void saveOptions()}
                />
              </div>
            </section>
            <p className={settingsUi.footer}>
              {desktop?.platform === 'darwin'
                ? 'macOS Replay'
                : desktop?.platform === 'linux'
                  ? 'Linux Replay'
                  : 'Windows Replay'}{' '}
              displays <strong>this {desktop?.platform === 'darwin' ? 'computer’s' : 'PC’s'} stats only</strong>. Because Google isolates Hidden App Folders
              per Cloud Project, the official Android app only discovers this {desktop?.platform === 'darwin' ? 'device' : 'PC'} in Drive if both share the same Cloud
              Project ID; otherwise use the 3-step phone sync below.
            </p>

            {/* 2. Easy Manual Sync PC Stats -> Official Android APK */}
            <h2 className={settingsUi.sectionHeader}>Sync PC Stats to Mobile Phone (Official Android App)</h2>
            <section className={settingsUi.group}>
              <div className="border-b border-white/10 bg-black/15 px-4 py-3.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="type-body-emphasized text-primary">
                    3 Easy Steps (Daily, Monthly, or Anytime — Never Double-Counts)
                  </span>
                  {driveState?.config.lastPhoneSyncAt ? (
                    <span className="type-callout text-secondary">
                      Last synced {new Date(driveState.config.lastPhoneSyncAt).toLocaleDateString()}
                    </span>
                  ) : null}
                </div>
                <ol className={settingsUi.steps}>
                  <li>
                    <strong>On Android BitChord:</strong> Go to <strong>Settings → Your data → Export data</strong> and
                    save <code>bitchord-backup-*.json</code> to <strong>Google Drive (My Drive)</strong> or phone storage.
                  </li>
                  <li>
                    <strong>Right here on {desktop?.platform === 'darwin' ? 'Mac' : 'PC'}:</strong> Pick your folder below and click{' '}
                    <strong>1-Click Sync Latest File</strong>, or click <strong>Choose Phone Backup (.json)</strong>.
                    BitChord Desktop adds only your new desktop listening minutes and keeps all phone stats &amp; settings intact.
                  </li>
                  <li>
                    <strong>Back on Android BitChord:</strong> Go to <strong>Settings → Your data → Import data</strong>{' '}
                    and pick the generated <code>bitchord-pc+phone-*.json</code> file.
                  </li>
                </ol>
              </div>

              <div className={settingsUi.controlRow}>
                <div className="flex items-center gap-3 min-w-0 flex-1">
                  <FolderSync size={18} className="text-secondary flex-none" />
                  <div className="min-w-0 flex-1">
                    <div className={settingsUi.rowLabel}>Drive / Downloads Folder</div>
                    <div className={settingsUi.rowDetail}>
                      Finds your phone’s latest <code>bitchord-backup-*.json</code> and writes the combined file back here.
                    </div>
                  </div>
                </div>
                <div className="flex items-center gap-2">
                  {syncFolders.length > 0 && (
                    <Select
                      label="Sync folder"
                      value={selectedFolder}
                      options={syncFolders.map((f) => ({ value: f, label: f.split(/[\\/]/).pop() || f }))}
                      onChange={(f) => {
                        setSelectedFolder(f);
                        void saveOptions({ syncFolder: f });
                      }}
                    />
                  )}
                  <button
                    type="button"
                    disabled={folderSyncing || !selectedFolder.trim()}
                    onClick={() => void handleSyncPhoneInFolder()}
                    className={settingsUi.inlineButton}
                  >
                    {folderSyncing ? 'Updating…' : '1-Click Sync Latest File'}
                  </button>
                </div>
              </div>

              <button
                type="button"
                disabled={folderSyncing}
                onClick={() => phoneFileRef.current?.click()}
                className={`${settingsUi.row} w-full cursor-pointer text-start`}
              >
                <div className="flex items-center gap-3">
                  <Smartphone size={18} className="text-secondary" />
                  <div>
                    <div className={settingsUi.rowLabel}>Choose Phone Backup (.json) Manually</div>
                    <div className={settingsUi.rowDetail}>
                      Adds new PC listening minutes into any Android <code>bitchord-backup-*.json</code> file you select.
                    </div>
                  </div>
                </div>
                <span className={settingsUi.value}>Select .json</span>
              </button>

              <Toggle
                label="Include full PC history (first-time or new phone)"
                detail="Keep off for normal daily/monthly updates so only newly played PC minutes are added."
                checked={fullHistoryForPhone}
                onChange={setFullHistoryForPhone}
              />
            </section>

            {/* 3. Local PC Backup / Restore */}
            <h2 className={settingsUi.sectionHeader}>PC Backup File (.json)</h2>
            <section className={settingsUi.group}>
              <button
                type="button"
                onClick={() => void handleExport()}
                className={`${settingsUi.row} w-full cursor-pointer text-start`}
              >
                <div className="flex items-center gap-3">
                  <Download size={18} className="text-secondary" />
                  <div>
                    <div className={settingsUi.rowLabel}>Export PC Backup (.json)</div>
                    <div className={settingsUi.rowDetail}>
                      Save this PC’s listening history as a standalone <code>.json</code> file.
                    </div>
                  </div>
                </div>
                <span className={settingsUi.value}>Export .json</span>
              </button>

              <button
                type="button"
                onClick={() => restoreFileRef.current?.click()}
                className={`${settingsUi.row} w-full cursor-pointer text-start`}
              >
                <div className="flex items-center gap-3">
                  <Upload size={18} className="text-secondary" />
                  <div>
                    <div className={settingsUi.rowLabel}>Restore PC Backup (.json)</div>
                    <div className={settingsUi.rowDetail}>
                      Restore a previously exported PC backup onto this computer.
                    </div>
                  </div>
                </div>
                <span className={settingsUi.value}>Choose .json</span>
              </button>

              <input
                ref={phoneFileRef}
                type="file"
                accept=".json,application/json"
                className="hidden"
                onChange={(e) => void handleMergePhoneFile(e.currentTarget.files?.[0])}
              />
              <input
                ref={restoreFileRef}
                type="file"
                accept=".json,application/json"
                className="hidden"
                onChange={(e) => void handleImportFile(e.currentTarget.files?.[0])}
              />
            </section>
          </>
        )}
      </div>
    </div>
  );
}
