/** Settings (minimal): Core binary path and status, default render preset, theme, agent host URL. Persisted by the host in the Studio state dir. */
import { userMessage } from "../state/errors.ts";
import { useEffect, useState } from "react";
import {
  Button,
  Callout,
  Dialog,
  FieldLabel,
  SegmentedGroup,
  SegmentedItem,
  Tag,
  TextField,
} from "@mosio/ui";
import { useStudio, useStudioContext } from "../state/react.ts";
import {
  PRESET_RE,
  validAgentHostUrl,
  type CoreCheckView,
  type StudioSettings,
  type Theme,
} from "../state/host-api.ts";

const CORE_TONE = {
  ok: "success",
  missing: "error",
  "not-executable": "error",
  error: "error",
} as const;

function SettingsForm({ onDone }: { onDone: () => void }) {
  const { controller } = useStudioContext();
  const view = useStudio((s) => s.settings);
  const hostAvailable = useStudio((s) => s.host.available);
  const [draft, setDraft] = useState<StudioSettings | null>(null);
  const [coreText, setCoreText] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [pending, setPending] = useState<CoreCheckView | null>(null);
  useEffect(() => {
    void controller.loadSettings();
  }, [controller]);
  useEffect(() => {
    if (view && !draft) {
      setDraft(view.settings);
      setCoreText(view.settings.coreBin ?? "");
    }
  }, [view, draft]);
  if (!hostAvailable)
    return (
      <Callout tone="warning">
        Settings are stored by the Studio host, which is not available.
      </Callout>
    );
  if (!view || !draft)
    return (
      <span className="text-xs text-text-secondary">Loading settings…</span>
    );
  const urlErr = validAgentHostUrl(draft.agentHostUrl);
  const presetErr = PRESET_RE.test(draft.renderPreset)
    ? null
    : "letters, digits, dash and underscore";
  const coreErr =
    coreText !== "" && !coreText.startsWith("/")
      ? "absolute path, or empty for the host's Core"
      : null;
  const savedCore = view.settings.coreBin ?? "";
  const coreChanged = coreText !== savedCore;
  const save = async (confirmCore = false) => {
    setErr(null);
    setSaving(true);
    try {
      const patch = view.browserOnly
        ? { theme: draft.theme }
        : {
            theme: draft.theme,
            renderPreset: draft.renderPreset,
            agentHostUrl: draft.agentHostUrl,
          };
      if (coreChanged && coreText !== "") {
        // a Core override runs for every project opened afterwards: check it (nothing is executed), then ask
        if (!confirmCore) {
          const c = await controller.checkCore(coreText);
          if (!c.safe) throw new Error(`Core binary refused: ${c.problem}`);
          setPending(c);
          return;
        }
        await controller.saveSettings({
          ...patch,
          coreBin: coreText,
          confirmCore: true,
        });
      } else
        await controller.saveSettings({
          ...patch,
          ...(coreChanged ? { coreBin: null } : {}),
        });
      onDone();
    } catch (e) {
      setErr(userMessage(e));
    } finally {
      setSaving(false);
    }
  };
  const core = view.core;
  const local = !view.browserOnly;
  // a theme picked applies (and is saved) at once; the other fields wait for Save
  const pickTheme = (theme: Theme) => {
    setDraft({ ...draft, theme });
    document.documentElement.dataset.theme = theme;
    void controller
      .saveSettings({ theme })
      .catch((e) => setErr(userMessage(e)));
  };
  return (
    <div className="flex flex-col gap-4" data-testid="settings-form">
      {local && (
        <div className="flex flex-col gap-1.5">
          <TextField
            label="Core binary override (absolute path; empty uses the host's)"
            testId="settings-core"
            value={coreText}
            onChange={
              view.coreOverrideAllowed
                ? (v) => (setPending(null), setCoreText(v))
                : undefined
            }
            placeholder={core.source === "host" ? core.path : undefined}
          />
          <div
            className="flex items-center gap-2 text-xs text-text-secondary"
            data-testid="core-status"
          >
            <Tag tone={CORE_TONE[core.status]}>{core.status}</Tag>
            <span className="min-w-0 truncate font-mono" title={core.path}>
              {core.path}
            </span>
            {core.version && <span>{core.version}</span>}
            {core.message && <span>{core.message}</span>}
          </div>
          <span className="text-[11px] text-text-secondary">
            {view.coreOverrideAllowed
              ? "A new Core is used for projects opened after saving. It runs with your permissions."
              : "Overriding the Core is off. Start the host with --allow-core-override to enable it."}
          </span>
          {pending && (
            <Callout tone="warning" testId="core-confirm">
              <span className="block">
                This program will run for every project you open:{" "}
                <span className="font-mono">{pending.realpath}</span>
              </span>
              <Button
                size="xs"
                variant="outline"
                className="mt-2"
                data-testid="settings-core-confirm"
                onClick={() => void save(true)}
              >
                Confirm and use this Core
              </Button>
            </Callout>
          )}
          {coreErr && (
            <span className="text-[11px] text-status-error">{coreErr}</span>
          )}
        </div>
      )}
      {local && (
        <div className="flex flex-col gap-1.5">
          <TextField
            label="Default render preset (the project's output preset; “default” always exists)"
            testId="settings-preset"
            value={draft.renderPreset}
            onChange={(v) => setDraft({ ...draft, renderPreset: v })}
          />
          {presetErr && (
            <span className="text-[11px] text-status-error">{presetErr}</span>
          )}
        </div>
      )}
      <div className="flex flex-col gap-1.5">
        <FieldLabel>Theme</FieldLabel>
        <SegmentedGroup
          surface="ground"
          aria-label="Theme"
          value={[draft.theme]}
          onValueChange={(v) => v[0] && pickTheme(v[0] as Theme)}
        >
          {(["dark", "light"] as const).map((t) => (
            <SegmentedItem
              key={t}
              value={t}
              data-testid={`theme-${t}`}
              className="px-3"
            >
              {t === "dark" ? "Dark" : "Light"}
            </SegmentedItem>
          ))}
        </SegmentedGroup>
      </div>
      {local && (
        <div className="flex flex-col gap-1.5">
          <TextField
            label="Agent host URL (empty = none)"
            testId="settings-agent-url"
            value={draft.agentHostUrl}
            onChange={(v) => setDraft({ ...draft, agentHostUrl: v })}
            placeholder="http://127.0.0.1:4320"
          />
          {urlErr && (
            <span className="text-[11px] text-status-error">{urlErr}</span>
          )}
        </div>
      )}
      <span className="text-[11px] text-text-secondary">
        {local
          ? "Saved in the Studio state directory (settings.json)"
          : "Saved in this browser, shared with the dashboard theme"}
      </span>
      {err && (
        <Callout tone="error" testId="settings-error">
          {err}
        </Callout>
      )}
      <div className="flex justify-end">
        <Button
          variant="primary"
          size="md"
          onClick={() => void save()}
          disabled={saving || !!pending || !!urlErr || !!presetErr || !!coreErr}
          data-testid="settings-save"
        >
          {saving ? "Saving…" : "Save"}
        </Button>
      </div>
    </div>
  );
}

export function SettingsDialog() {
  const { controller } = useStudioContext();
  const open = useStudio((s) => s.dialog === "settings");
  return (
    <Dialog
      open={open}
      onOpenChange={(o) => !o && controller.setDialog(null)}
      title="Settings"
      testId="dialog-settings"
    >
      {open && <SettingsForm onDone={() => controller.setDialog(null)} />}
    </Dialog>
  );
}
