/// Keeps files in this browser. They are in IndexedDB, which holds bytes as they are, and many more of
/// them than the few megabytes of text of the local storage.

const DATABASE = "tonemill-preset-browser";
const FILES = "midi files";

export interface Kept {
  name: string;
  bytes: Uint8Array<ArrayBuffer>;
}

function answer<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function open(): Promise<IDBDatabase> {
  // Where storage is forbidden, some browsers throw here already.
  const request = indexedDB.open(DATABASE, 1);
  request.onupgradeneeded = () => request.result.createObjectStore(FILES, { autoIncrement: true });
  return answer(request);
}

/// Does something with the files, and waits until it is on the disk.
async function change<T>(action: (files: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const database = await open();
  try {
    const transaction = database.transaction(FILES, "readwrite", { durability: "strict" });
    const done = new Promise<void>((resolve, reject) => {
      transaction.oncomplete = () => resolve();
      transaction.onabort = () => reject(transaction.error);
    });
    const [result] = await Promise.all([answer(action(transaction.objectStore(FILES))), done]);
    return result;
  } finally {
    database.close();
  }
}

/// All files with their keys, in the order in which they came.
export async function allKept(): Promise<[key: IDBValidKey, file: Kept][]> {
  const database = await open();
  try {
    const files = database.transaction(FILES).objectStore(FILES);
    const [keys, values] = await Promise.all([answer(files.getAllKeys()), answer(files.getAll())]);
    return keys.map((key, index) => [key, values[index] as Kept]);
  } finally {
    database.close();
  }
}

export async function isKept(key: IDBValidKey): Promise<boolean> {
  const database = await open();
  try {
    return await answer(database.transaction(FILES).objectStore(FILES).count(key)) > 0;
  } finally {
    database.close();
  }
}

/// Gives the key with which the file is forgotten.
export async function keep({ name, bytes }: Kept): Promise<IDBValidKey> {
  const key = await change((files) => files.add({ name, bytes }));
  // Otherwise the browser may clear it away when the disk is nearly full. It can refuse, or ask people,
  // and the file is kept either way.
  navigator.storage?.persist?.().catch((error) => console.warn(error));
  return key;
}

export async function forget(key: IDBValidKey): Promise<void> {
  await change((files) => files.delete(key));
}
