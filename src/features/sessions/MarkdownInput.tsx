import { forwardRef, useEffect, useImperativeHandle, useRef } from "react";
import { Compartment, EditorState, type Extension, RangeSet, RangeSetBuilder, StateEffect, StateField } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  drawSelection,
  EditorView,
  GutterMarker,
  gutterLineClass,
  keymap,
  lineNumbers,
  placeholder as placeholderExt,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { bracketMatching, HighlightStyle, syntaxHighlighting, syntaxTree } from "@codemirror/language";
import { oneDark } from "@codemirror/theme-one-dark";
import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { languages } from "@codemirror/language-data";
import { tags } from "@lezer/highlight";
import classes from "./sessions.module.css";

export interface MarkdownInputHandle {
  focus: () => void;
  /** Replaces the whole text (and puts the cursor at the end). */
  setText: (text: string) => void;
}

interface MarkdownInputProps {
  initial: string;
  placeholder: string;
  disabled?: boolean;
  autoFocus?: boolean;
  onChange: (text: string) => void;
  /** Cmd/Ctrl+Enter. */
  onSubmit: () => void;
  /** Shift+Tab. */
  onShiftTab?: () => void;
  /** Return true when the paste was handled (files attached) so the text is not inserted. */
  onPaste?: (e: ClipboardEvent) => boolean;
  /** Escape (editor variant only). */
  onEscape?: () => void;
  /** Cmd/Ctrl+Shift+F (inline variant only): open the focus editor. */
  onExpand?: () => void;
  /** "inline": the chat's prompt box. "editor": full-screen code editor look for focus mode. */
  variant?: "inline" | "editor";
}

/** Markdown shown as it is written: headings, bold, italics, code and lists look the part while the text stays Markdown. */
const markdownStyle = HighlightStyle.define([
  { tag: tags.heading1, fontSize: "1.35em", fontWeight: "700", color: "var(--mantine-color-gray-0)" },
  { tag: tags.heading2, fontSize: "1.2em", fontWeight: "700", color: "var(--mantine-color-gray-0)" },
  { tag: [tags.heading3, tags.heading4, tags.heading5, tags.heading6], fontWeight: "700", color: "var(--mantine-color-gray-0)" },
  { tag: tags.strong, fontWeight: "700", color: "var(--mantine-color-gray-0)" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: tags.strikethrough, textDecoration: "line-through" },
  { tag: tags.link, color: "var(--mantine-color-indigo-3)", textDecoration: "underline" },
  { tag: tags.url, color: "var(--mantine-color-indigo-3)" },
  { tag: tags.quote, color: "var(--mantine-color-gray-5)", fontStyle: "italic" },
  { tag: tags.monospace, fontFamily: "var(--mantine-font-family-monospace)", fontSize: "0.92em", color: "#e8b77d" },
  { tag: tags.processingInstruction, color: "var(--mantine-color-gray-6)" },
  { tag: tags.contentSeparator, color: "var(--mantine-color-gray-6)" },
  // Code inside fenced blocks (highlighted by their language).
  { tag: tags.keyword, color: "#c678dd" },
  { tag: [tags.string, tags.special(tags.string)], color: "#98c379" },
  { tag: [tags.number, tags.bool, tags.null], color: "#d19a66" },
  { tag: tags.comment, color: "var(--mantine-color-gray-6)", fontStyle: "italic" },
  { tag: [tags.function(tags.variableName), tags.function(tags.propertyName)], color: "#61afef" },
  { tag: [tags.typeName, tags.className], color: "#e5c07b" },
  { tag: tags.propertyName, color: "#e06c75" },
]);

const codeLine = Decoration.line({ class: "cm-md-code" });
const quoteLine = Decoration.line({ class: "cm-md-quote" });

/** Background for fenced code blocks and a bar for quotes, one line at a time. */
const blockLines = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = this.build(view);
    }
    update(update: ViewUpdate) {
      if (update.docChanged || update.viewportChanged || syntaxTree(update.startState) !== syntaxTree(update.state)) {
        this.decorations = this.build(update.view);
      }
    }
    build(view: EditorView): DecorationSet {
      const lines = new Map<number, Decoration>();
      for (const { from, to } of view.visibleRanges) {
        syntaxTree(view.state).iterate({
          from,
          to,
          enter: (node) => {
            const deco = node.name === "FencedCode" || node.name === "CodeBlock" ? codeLine : node.name === "Blockquote" ? quoteLine : null;
            if (!deco) return;
            for (let pos = node.from; pos <= node.to; ) {
              const line = view.state.doc.lineAt(pos);
              lines.set(line.from, deco);
              pos = line.to + 1;
            }
            return false;
          },
        });
      }
      const builder = new RangeSetBuilder<Decoration>();
      for (const from of [...lines.keys()].sort((a, b) => a - b)) builder.add(from, from, lines.get(from)!);
      return builder.finish();
    }
  },
  { decorations: (v) => v.decorations },
);

/** Line under the mouse in the focus editor (start of the line), or null. */
const setHoverLine = StateEffect.define<number | null>();
const hoverLineField = StateField.define<number | null>({
  create: () => null,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setHoverLine)) return e.value;
    return value !== null && tr.docChanged ? tr.state.doc.lineAt(tr.changes.mapPos(value)).from : value;
  },
});
const hoverLineDeco = Decoration.line({ class: "cm-hoverLine" });
const hoverGutterMarker = new (class extends GutterMarker {
  elementClass = "cm-hoverLineGutter";
})();

/** Highlights the line under the mouse (text and number), instead of the cursor's line. */
const hoverLine: Extension = [
  hoverLineField,
  EditorView.decorations.compute([hoverLineField], (state) => {
    const at = state.field(hoverLineField);
    return at === null ? Decoration.none : Decoration.set(hoverLineDeco.range(at));
  }),
  gutterLineClass.compute([hoverLineField], (state) => {
    const at = state.field(hoverLineField);
    return at === null ? RangeSet.empty : RangeSet.of(hoverGutterMarker.range(at));
  }),
  ViewPlugin.define((view) => {
    const show = (at: number | null) => {
      if (view.state.field(hoverLineField) !== at) view.dispatch({ effects: setHoverLine.of(at) });
    };
    const move = (e: MouseEvent) => {
      const block = view.lineBlockAtHeight(e.clientY - view.documentTop);
      const inside = e.clientY - view.documentTop <= block.bottom && block.from <= view.state.doc.length;
      show(inside ? view.state.doc.lineAt(block.from).from : null);
    };
    const leave = () => show(null);
    view.scrollDOM.addEventListener("mousemove", move);
    view.scrollDOM.addEventListener("mouseleave", leave);
    return {
      destroy() {
        view.scrollDOM.removeEventListener("mousemove", move);
        view.scrollDOM.removeEventListener("mouseleave", leave);
      },
    };
  }),
];

const theme = EditorView.theme(
  {
    "&": { background: "transparent", color: "var(--mantine-color-gray-2)", fontSize: "var(--mantine-font-size-sm)" },
    "&.cm-focused": { outline: "none" },
    ".cm-scroller": { fontFamily: "var(--mantine-font-family)", lineHeight: "1.55", minHeight: "3.1em", maxHeight: "300px", overflow: "auto" },
    ".cm-content": { padding: "2px 0", caretColor: "var(--mantine-color-gray-0)" },
    ".cm-line": { padding: "0 2px" },
    ".cm-placeholder": { color: "var(--mantine-color-placeholder)" },
    ".cm-cursor": { borderLeftColor: "var(--mantine-color-gray-0)" },
    "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": { background: "rgba(76, 110, 245, 0.35) !important" },
    ".cm-md-code": { background: "#141517", fontFamily: "var(--mantine-font-family-monospace)", fontSize: "0.92em" },
    ".cm-md-quote": { borderLeft: "3px solid var(--mantine-color-gray-6)", paddingLeft: "8px" },
  },
  { dark: true },
);

/** Full-screen focus mode: a plain code editor, monospaced with line numbers. */
const editorTheme = EditorView.theme(
  {
    "&": { height: "100%", fontSize: "15px" },
    "&.cm-focused": { outline: "none" },
    ".cm-scroller": { fontFamily: "var(--mantine-font-family-monospace)", lineHeight: "1.65", overflow: "auto" },
    ".cm-content": { padding: "24px 0 40vh", caretColor: "#e5e7eb" },
    ".cm-gutters": { background: "#282c34", border: "none", color: "#4b5059", paddingLeft: "12px" },
    ".cm-activeLine, .cm-activeLineGutter": { background: "transparent" },
    ".cm-hoverLine": { background: "rgba(255, 255, 255, 0.035)" },
    ".cm-gutterElement.cm-hoverLineGutter": { background: "rgba(255, 255, 255, 0.035)", color: "#9aa0aa" },
    ".cm-line": { padding: "0 24px 0 12px" },
    ".cm-placeholder": { color: "#4b5059" },
    ".cm-md-code": { background: "rgba(0, 0, 0, 0.25)" },
    ".cm-md-quote": { borderLeft: "3px solid #4b5059", paddingLeft: "8px" },
  },
  { dark: true },
);

/**
 * The prompt box: Enter adds a line (continuing lists and quotes), Cmd/Ctrl+Enter sends. The text is
 * plain Markdown, shown with its formatting while it is typed; that Markdown is what Claude gets.
 */
export const MarkdownInput = forwardRef<MarkdownInputHandle, MarkdownInputProps>(function MarkdownInput(
  { initial, placeholder, disabled = false, autoFocus, onChange, onSubmit, onShiftTab, onPaste, onEscape, onExpand, variant = "inline" },
  ref,
) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const editable = useRef(new Compartment());
  const hint = useRef(new Compartment());
  // The editor is built once; callbacks are read through refs so they stay current.
  const handlers = useRef({ onChange, onSubmit, onShiftTab, onPaste, onEscape, onExpand });
  handlers.current = { onChange, onSubmit, onShiftTab, onPaste, onEscape, onExpand };

  useImperativeHandle(ref, () => ({
    focus: () => view.current?.focus(),
    setText: (text: string) => {
      const v = view.current;
      if (!v) return;
      v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: text }, selection: { anchor: text.length } });
      v.focus();
    },
  }));

  useEffect(() => {
    const isEditor = variant === "editor";
    const extensions: Extension[] = [
      history(),
      keymap.of([
        { key: "Mod-Enter", preventDefault: true, run: () => (handlers.current.onSubmit(), true) },
        { key: "Shift-Tab", preventDefault: true, run: () => (handlers.current.onShiftTab?.(), true) },
        {
          key: "Escape",
          run: () => {
            if (!isEditor || !handlers.current.onEscape) return false;
            handlers.current.onEscape();
            return true;
          },
        },
        {
          key: "Mod-Shift-f",
          preventDefault: true,
          run: () => {
            if (isEditor || !handlers.current.onExpand) return false;
            handlers.current.onExpand();
            return true;
          },
        },
        ...historyKeymap,
        ...defaultKeymap,
      ]),
      markdown({ base: markdownLanguage, codeLanguages: languages }),
      ...(isEditor
        ? [lineNumbers(), hoverLine, drawSelection(), bracketMatching(), oneDark, editorTheme]
        : [syntaxHighlighting(markdownStyle), theme]),
      blockLines,
      EditorView.lineWrapping,
      editable.current.of([EditorView.editable.of(!disabled), EditorState.readOnly.of(disabled)]),
      hint.current.of(placeholderExt(placeholder)),
      EditorView.contentAttributes.of({ "aria-label": placeholder, spellcheck: "true" }),
      EditorView.updateListener.of((u) => {
        if (u.docChanged) handlers.current.onChange(u.state.doc.toString());
      }),
      EditorView.domEventHandlers({
        paste: (e) => handlers.current.onPaste?.(e) ?? false,
      }),
    ];
    const v = new EditorView({
      parent: host.current!,
      state: EditorState.create({ doc: initial, extensions, selection: { anchor: initial.length } }),
    });
    view.current = v;
    if (autoFocus) requestAnimationFrame(() => v.focus());
    return () => {
      v.destroy();
      view.current = null;
    };
    // Built once per mount; `initial` only seeds it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    view.current?.dispatch({ effects: editable.current.reconfigure([EditorView.editable.of(!disabled), EditorState.readOnly.of(disabled)]) });
  }, [disabled]);

  useEffect(() => {
    view.current?.dispatch({ effects: hint.current.reconfigure(placeholderExt(placeholder)) });
  }, [placeholder]);

  return <div ref={host} className={variant === "editor" ? classes.focusEditor : classes.markdownInput} data-composer />;
});
