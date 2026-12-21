/**
 * CodeMirror 6 editor for one file at a time (HTML, CSS or JS). One EditorState per open file is kept so undo history,
 * selection and scroll survive tab switches. Diagnostics come from `mosio check` (see diagnostics.ts) and are drawn
 * inline (underline, gutter marker, tooltip with the computed fix). The editor reports text changes and Mod-S; it
 * knows nothing about revisions or the runtime.
 */
import { useEffect, useRef } from "react";
import { Annotation, EditorState, type Extension } from "@codemirror/state";
import { EditorView, drawSelection, highlightActiveLine, highlightActiveLineGutter, keymap, lineNumbers } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { HighlightStyle, bracketMatching, foldGutter, indentOnInput, syntaxHighlighting } from "@codemirror/language";
import { html } from "@codemirror/lang-html";
import { css } from "@codemirror/lang-css";
import { javascript } from "@codemirror/lang-javascript";
import { linter, lintGutter, setDiagnostics, type Diagnostic } from "@codemirror/lint";
import { tags as t } from "@lezer/highlight";
import { toDiagnostics, type Problem } from "./diagnostics.ts";

const External = Annotation.define<boolean>();

const highlight = HighlightStyle.define([
  { tag: [t.keyword, t.operatorKeyword, t.controlKeyword, t.definitionKeyword, t.moduleKeyword], color: "#c4a1ff" },
  { tag: [t.string, t.special(t.string), t.attributeValue], color: "#9ee7a0" },
  { tag: [t.number, t.bool, t.null, t.atom], color: "#ffa66e" },
  { tag: [t.comment, t.lineComment, t.blockComment], color: "#7b8494", fontStyle: "italic" },
  { tag: [t.tagName, t.angleBracket], color: "#7fb4ff" },
  { tag: [t.attributeName, t.propertyName], color: "#ffd479" },
  { tag: [t.function(t.variableName), t.function(t.propertyName), t.className], color: "#8fd0ff" },
  { tag: [t.definition(t.variableName), t.variableName], color: "#e6e9ef" },
  { tag: [t.punctuation, t.separator, t.bracket, t.operator], color: "#aab2c0" },
  { tag: [t.color, t.unit, t.constant(t.name)], color: "#ffa66e" },
  { tag: t.invalid, color: "#ff7b7b" },
]);

// Colours are the Studio's variables (Wonder tokens from @mosio/ui); nothing is defined here.
const theme = EditorView.theme(
  {
    "&": { height: "100%", color: "var(--text-primary)", backgroundColor: "var(--surface-card)", fontSize: "12.5px" },
    ".cm-scroller": { fontFamily: 'ui-monospace, "SF Mono", Menlo, Consolas, monospace', lineHeight: "1.55", overflow: "auto" },
    ".cm-content": { caretColor: "var(--accent-blue-text)", padding: "6px 0" },
    ".cm-gutters": { backgroundColor: "var(--surface-raised)", color: "var(--text-secondary)", border: "none", borderRight: "1px solid var(--border-default)" },
    ".cm-activeLine": { backgroundColor: "var(--surface-hover)" },
    ".cm-activeLineGutter": { backgroundColor: "var(--surface-hover)", color: "var(--text-primary)" },
    "&.cm-focused": { outline: "none" },
    "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": { backgroundColor: "var(--accent-blue-glow)" },
    ".cm-tooltip": { backgroundColor: "var(--surface-raised)", color: "var(--text-primary)", border: "1px solid var(--border-strong)", borderRadius: "8px" },
    ".cm-diagnostic": { whiteSpace: "pre-wrap", fontFamily: "var(--font-body)", fontSize: "12px", padding: "6px 10px" },
    ".cm-lintRange-warning": { backgroundImage: "none", textDecoration: "underline wavy var(--status-warning)", textUnderlineOffset: "3px" },
    ".cm-lintRange-error": { backgroundImage: "none", textDecoration: "underline wavy var(--status-error)", textUnderlineOffset: "3px" },
  },
  { dark: true },
);

export const languageOf = (path: string): Extension => {
  const ext = path.split(".").pop()?.toLowerCase();
  return ext === "css" ? css() : ext === "html" ? html({ matchClosingTags: true, autoCloseTags: true }) : javascript();
};

export interface CodeEditorProps {
  path: string;
  /** the buffer's text; the editor follows it when it changes from outside (reload, project change) */
  text: string;
  problems: readonly Problem[];
  /** jump request from the Problems list */
  reveal: { file: string; line: number; n: number } | null;
  onChange: (path: string, text: string) => void;
  onSave: (path: string) => void;
}

type Host = HTMLDivElement & { __cm?: EditorView };

export function CodeEditor({ path, text, problems, reveal, onChange, onSave }: CodeEditorProps) {
  const hostRef = useRef<Host>(null);
  const viewRef = useRef<EditorView | null>(null);
  const states = useRef(new Map<string, EditorState>());
  const cur = useRef(path);
  const cb = useRef({ onChange, onSave });
  cb.current = { onChange, onSave };

  const makeState = (p: string, doc: string) =>
    EditorState.create({
      doc,
      extensions: [
        lineNumbers(),
        highlightActiveLineGutter(),
        foldGutter(),
        history(),
        drawSelection(),
        indentOnInput(),
        bracketMatching(),
        highlightActiveLine(),
        syntaxHighlighting(highlight),
        languageOf(p),
        lintGutter(),
        linter(null),
        keymap.of([{ key: "Mod-s", preventDefault: true, run: () => (cb.current.onSave(p), true) }, indentWithTab, ...defaultKeymap, ...historyKeymap]),
        theme,
        EditorView.updateListener.of((u) => {
          if (u.docChanged && !u.transactions.some((tr) => tr.annotation(External))) cb.current.onChange(p, u.state.doc.toString());
        }),
      ],
    });

  useEffect(() => {
    const host = hostRef.current!;
    const view = new EditorView({ parent: host, state: makeState(path, text) });
    viewRef.current = view;
    host.__cm = view; // test hook: the e2e edits through the same transaction path as typing
    return () => {
      view.destroy();
      viewRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // another file became active: park this file's state, restore (or create) the other's
  useEffect(() => {
    const view = viewRef.current;
    if (!view || cur.current === path) return;
    states.current.set(cur.current, view.state);
    cur.current = path;
    view.setState(states.current.get(path) ?? makeState(path, text));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path]);

  // the buffer changed from outside the editor (reload after a conflict, an agent edit)
  useEffect(() => {
    const view = viewRef.current;
    if (!view || cur.current !== path) return;
    if (view.state.doc.length !== text.length || view.state.doc.toString() !== text) {
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text }, annotations: External.of(true) });
    }
  }, [text, path]);

  // inline diagnostics of this file
  useEffect(() => {
    const view = viewRef.current;
    const host = hostRef.current;
    if (!view || !host || cur.current !== path) return;
    const doc = view.state.doc;
    const diags = toDiagnostics(problems, path, (n) => {
      if (n < 1 || n > doc.lines) return null;
      const l = doc.line(n);
      const lead = l.text.length - l.text.trimStart().length;
      return { from: l.from + lead, to: l.to };
    });
    view.dispatch(setDiagnostics(view.state, diags as Diagnostic[]));
    host.dataset.diagnosticLines = diags.map((d) => doc.lineAt(d.from).number).join(",");
  }, [problems, path, text]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view || !reveal || reveal.file !== path || cur.current !== path) return;
    const doc = view.state.doc;
    if (reveal.line < 1 || reveal.line > doc.lines) return;
    const l = doc.line(reveal.line);
    view.dispatch({ selection: { anchor: l.from }, effects: EditorView.scrollIntoView(l.from, { y: "center" }) });
    view.focus();
  }, [reveal?.n]); // eslint-disable-line react-hooks/exhaustive-deps

  return <div ref={hostRef} className="h-full min-h-0 [&_.cm-editor]:h-full" data-testid="code-editor" data-path={path} data-diagnostic-lines="" />;
}
