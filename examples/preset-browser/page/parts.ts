/// What several parts of the page use.

/// The part of the page with this id.
export function part<T extends Element = HTMLElement>(id: string): T {
  const found = document.getElementById(id);
  if (!found) throw new Error(`The page has no ${id}`);
  return found as unknown as T;
}

export const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);
