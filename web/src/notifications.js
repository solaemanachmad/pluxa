import { writable } from 'svelte/store';

const queue = writable([]);
const timers = new Map();
let nextId = 0;

export const notifications = { subscribe: queue.subscribe };

export function pauseNotification(id) {
  clearTimeout(timers.get(id));
  timers.delete(id);
}

export function dismissNotification(id) {
  pauseNotification(id);
  queue.update(items => items.filter(item => item.id !== id));
}

export function resumeNotification(item) {
  pauseNotification(item.id);
  timers.set(item.id, setTimeout(() => dismissNotification(item.id), item.duration));
}

export function notify(message, type = 'success') {
  if (!message) return;
  queue.update(items => {
    if (items.some(item => item.message === message && item.type === type)) return items;
    if (items.length === 3) pauseNotification(items[0].id);
    const item = { id: ++nextId, message, type, duration: type === 'error' ? 10000 : 6000 };
    resumeNotification(item);
    return [...items.slice(-2), item];
  });
}
