// Device tools are advertised by the Agent. Mode still controls the Hub and Agent policy.
export function deviceCapabilities(device) {
  const modules = new Set(device?.modules ?? []);
  const tools = new Map((device?.tools ?? []).map(tool => [tool.name, tool]));
  const full = device?.mode === 'full';
  const interactiveTerminal = full && tools.has('pty_session') &&
    (modules.has('pty-systemd-v1') || modules.has('pty-conpty-v1'));

  return {
    terminal: interactiveTerminal || (full && (tools.has('run') || tools.has('shell_exec'))),
    interactiveTerminal,
    screen: full && tools.has('screen'),
    screenInput: full && tools.has('screen') &&
      ['click', 'type', 'scroll'].every(name => tools.has(name)),
    windows: full && tools.has('desktop_windows') && tools.has('desktop_focus'),
    clipboard: full && modules.has('clipboard-opt-in-v1') ? tools.get('clip') : undefined
  };
}
