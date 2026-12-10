<script>
  import { onDestroy, onMount } from 'svelte';
  import { Compartment, EditorState } from '@codemirror/state';
  import {
    EditorView,
    drawSelection,
    dropCursor,
    highlightActiveLine,
    highlightActiveLineGutter,
    keymap,
    lineNumbers as cmLineNumbers,
    placeholder as cmPlaceholder,
    rectangularSelection,
  } from '@codemirror/view';
  import {
    defaultKeymap,
    history,
    historyKeymap,
    indentWithTab,
  } from '@codemirror/commands';
  import {
    HighlightStyle,
    StreamLanguage,
    bracketMatching,
    foldGutter,
    foldKeymap,
    indentOnInput,
    syntaxHighlighting,
  } from '@codemirror/language';
  import { closeBrackets, closeBracketsKeymap } from '@codemirror/autocomplete';
  import { highlightSelectionMatches, searchKeymap } from '@codemirror/search';
  import { python } from '@codemirror/lang-python';
  import { markdown } from '@codemirror/lang-markdown';
  import { json } from '@codemirror/lang-json';
  import { tags as t } from '@lezer/highlight';

  const latexLanguage = StreamLanguage.define({
    startState: () => ({ inMath: false }),
    token(stream, state) {
      if (stream.match(/^%.*/)) return 'comment';
      if (stream.match(/^\$\$/)) {
        state.inMath = !state.inMath;
        return 'keyword';
      }
      if (stream.peek() === '$') {
        stream.next();
        state.inMath = !state.inMath;
        return 'keyword';
      }
      if (stream.match(/^\\(?:begin|end|section|subsection|subsubsection|documentclass|usepackage|title|author|cite|ref|label|bibliography|bibliographystyle|caption|includegraphics)\b/)) {
        return 'keyword';
      }
      if (stream.match(/^\\[a-zA-Z@]+\*?/) || stream.match(/^\\[^a-zA-Z\s]/)) {
        return 'function';
      }
      if (stream.match(/^[{}[\]]/)) return 'bracket';
      if (state.inMath) {
        if (stream.match(/^[0-9]+(?:\.[0-9]+)?/)) return 'number';
        stream.next();
        return 'string';
      }
      if (stream.match(/^[&^_~]/)) return 'operator';
      stream.next();
      return null;
    },
  });

  let {
    value = '',
    language = 'python', // 'python' | 'markdown' | 'json' | 'latex'
    placeholder = '',
    lineNumbers = true,
    minHeight = '76px',
    maxHeight = '',
    readOnly = false,
    ariaLabel = 'Code editor',
    onChange,
    onSave,
    onShiftEnter,
  } = $props();

  let hostEl = $state(null);
  let view = null;
  let lastDoc = '';

  const langCompartment = new Compartment();
  const placeholderCompartment = new Compartment();
  const gutterCompartment = new Compartment();
  const readOnlyCompartment = new Compartment();

  const pluxaHighlight = HighlightStyle.define([
    { tag: [t.keyword, t.controlKeyword, t.operatorKeyword, t.definitionKeyword, t.moduleKeyword], color: 'var(--cm-kw)', fontWeight: '500' },
    { tag: [t.function(t.variableName), t.function(t.propertyName), t.labelName], color: 'var(--cm-fn)' },
    { tag: [t.string, t.special(t.string), t.regexp], color: 'var(--cm-str)' },
    { tag: [t.number, t.integer, t.float, t.bool, t.null, t.atom], color: 'var(--cm-num)' },
    { tag: [t.typeName, t.className, t.standard(t.variableName), t.special(t.variableName)], color: 'var(--cm-type)' },
    { tag: [t.comment, t.lineComment, t.blockComment, t.docComment], color: 'var(--cm-comment)', fontStyle: 'italic' },
    { tag: [t.operator, t.punctuation, t.separator, t.bracket, t.paren, t.squareBracket, t.brace], color: 'var(--cm-op)' },
    { tag: [t.heading, t.heading1, t.heading2, t.heading3], color: 'var(--cm-heading)', fontWeight: '600' },
    { tag: [t.strong], fontWeight: '600', color: 'var(--text)' },
    { tag: [t.emphasis], fontStyle: 'italic' },
    { tag: [t.link, t.url], color: 'var(--cm-fn)', textDecoration: 'underline' },
    { tag: [t.monospace], color: 'var(--cm-str)' },
    { tag: [t.propertyName], color: 'var(--text)' },
    { tag: [t.invalid], color: 'var(--red)' },
  ]);

  const pluxaTheme = EditorView.theme({
    '&': {
      backgroundColor: 'var(--surface)',
      color: 'var(--text)',
      fontSize: '13px',
      fontFamily: "'JetBrains Mono', ui-monospace, SFMono-Regular, Consolas, monospace",
    },
    '&.cm-focused': {
      outline: 'none',
    },
    '.cm-scroller': {
      fontFamily: "'JetBrains Mono', ui-monospace, SFMono-Regular, Consolas, monospace",
      lineHeight: '1.55',
      overflow: 'auto',
    },
    '.cm-content': {
      padding: '10px 12px',
      caretColor: 'var(--accent)',
    },
    '.cm-line': {
      padding: '0 2px',
    },
    '.cm-gutters': {
      backgroundColor: 'var(--bg-subtle)',
      color: 'var(--text-muted)',
      borderRight: '1px solid var(--border)',
      minWidth: '38px',
      userSelect: 'none',
    },
    '.cm-lineNumbers .cm-gutterElement': {
      padding: '0 8px 0 6px',
      fontSize: '11.5px',
      opacity: '0.75',
    },
    '.cm-foldGutter .cm-gutterElement': {
      padding: '0 4px',
      fontSize: '11px',
      opacity: '0.65',
    },
    '.cm-activeLine': {
      backgroundColor: 'var(--cm-active-line)',
    },
    '.cm-activeLineGutter': {
      backgroundColor: 'var(--cm-active-line)',
      color: 'var(--text)',
    },
    '.cm-cursor, .cm-dropCursor': {
      borderLeftColor: 'var(--accent)',
      borderLeftWidth: '2px',
    },
    '&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection': {
      backgroundColor: 'var(--cm-selection)',
    },
    '.cm-selectionMatch': {
      backgroundColor: 'var(--accent-bg)',
      borderRadius: '2px',
    },
    '.cm-matchingBracket, .cm-nonmatchingBracket': {
      backgroundColor: 'var(--accent-bg)',
      outline: '1px solid var(--accent-border)',
      borderRadius: '2px',
    },
    '.cm-placeholder': {
      color: 'var(--text-muted)',
      opacity: '0.75',
    },
    '.cm-panels': {
      backgroundColor: 'var(--surface-raised)',
      color: 'var(--text)',
      borderTop: '1px solid var(--border)',
    },
    '.cm-panels .cm-button': {
      backgroundImage: 'none',
      backgroundColor: 'var(--surface)',
      color: 'var(--text)',
      border: '1px solid var(--border)',
      borderRadius: '6px',
      padding: '2px 8px',
      fontSize: '12px',
      cursor: 'pointer',
    },
    '.cm-panels input': {
      backgroundColor: 'var(--bg-subtle)',
      color: 'var(--text)',
      border: '1px solid var(--border)',
      borderRadius: '6px',
      padding: '3px 7px',
      fontSize: '12px',
    },
  });

  function languageExtension(lang) {
    if (lang === 'markdown') return markdown();
    if (lang === 'json') return json();
    if (lang === 'latex') return latexLanguage;
    return python();
  }

  function gutterExtension(showNumbers) {
    if (!showNumbers) return [];
    return [cmLineNumbers(), foldGutter(), highlightActiveLineGutter()];
  }

  onMount(() => {
    lastDoc = value ?? '';
    const state = EditorState.create({
      doc: lastDoc,
      extensions: [
        pluxaTheme,
        syntaxHighlighting(pluxaHighlight),
        gutterCompartment.of(gutterExtension(lineNumbers)),
        langCompartment.of(languageExtension(language)),
        placeholderCompartment.of(placeholder ? cmPlaceholder(placeholder) : []),
        readOnlyCompartment.of(EditorState.readOnly.of(readOnly)),
        EditorView.contentAttributes.of({ 'aria-label': ariaLabel }),
        EditorView.lineWrapping,
        history(),
        drawSelection(),
        dropCursor(),
        indentOnInput(),
        bracketMatching(),
        closeBrackets(),
        rectangularSelection(),
        highlightActiveLine(),
        highlightSelectionMatches(),
        keymap.of([
          {
            key: 'Mod-s',
            preventDefault: true,
            run: () => {
              onSave?.();
              return true;
            },
          },
          {
            key: 'Shift-Enter',
            run: () => {
              if (!onShiftEnter) return false;
              onShiftEnter();
              return true;
            },
          },
          ...closeBracketsKeymap,
          ...defaultKeymap,
          ...searchKeymap,
          ...historyKeymap,
          ...foldKeymap,
          indentWithTab,
        ]),
        EditorView.updateListener.of((update) => {
          if (!update.docChanged) return;
          const next = update.state.doc.toString();
          lastDoc = next;
          onChange?.(next);
        }),
      ],
    });

    view = new EditorView({ state, parent: hostEl });
  });

  $effect(() => {
    const incoming = value ?? '';
    if (!view || incoming === lastDoc) return;
    const current = view.state.doc.toString();
    if (incoming === current) {
      lastDoc = incoming;
      return;
    }
    lastDoc = incoming;
    view.dispatch({
      changes: { from: 0, to: current.length, insert: incoming },
    });
  });

  $effect(() => {
    const lang = language;
    if (!view) return;
    view.dispatch({
      effects: langCompartment.reconfigure(languageExtension(lang)),
    });
  });

  $effect(() => {
    const ph = placeholder;
    if (!view) return;
    view.dispatch({
      effects: placeholderCompartment.reconfigure(ph ? cmPlaceholder(ph) : []),
    });
  });

  $effect(() => {
    const show = lineNumbers;
    if (!view) return;
    view.dispatch({
      effects: gutterCompartment.reconfigure(gutterExtension(show)),
    });
  });

  $effect(() => {
    const ro = readOnly;
    if (!view) return;
    view.dispatch({
      effects: readOnlyCompartment.reconfigure(EditorState.readOnly.of(ro)),
    });
  });

  onDestroy(() => {
    view?.destroy();
    view = null;
  });

  export function focus() {
    view?.focus();
  }
</script>

<div
  class="cm-pluxa-host"
  style={`--cm-min-h:${minHeight};${maxHeight ? `--cm-max-h:${maxHeight};` : ''}`}
  bind:this={hostEl}
></div>

<style>
  .cm-pluxa-host {
    width: 100%;
    min-width: 0;
  }
  .cm-pluxa-host :global(.cm-editor) {
    min-height: var(--cm-min-h, 76px);
    max-height: var(--cm-max-h, none);
  }
  .cm-pluxa-host :global(.cm-scroller) {
    min-height: var(--cm-min-h, 76px);
    max-height: var(--cm-max-h, none);
  }
</style>
