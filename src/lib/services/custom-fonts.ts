// Offline-first custom local font manager (IndexedDB + FontFace API)
// Supports .ttf, .otf, .woff, and .woff2 across Desktop, Android, and iOS WebViews.

export type CustomFontFormat = 'ttf' | 'otf' | 'woff' | 'woff2';

export interface CustomFontMeta {
    id: string;
    name: string;
    familyName: string;
    format: CustomFontFormat;
    sizeBytes: number;
    addedAt: number;
}

interface StoredFontRecord extends CustomFontMeta {
    data: ArrayBuffer;
}

const DB_NAME = 'audion_custom_fonts_v1';
const STORE_NAME = 'fonts';
export const MAX_CUSTOM_FONT_BYTES = 10 * 1024 * 1024; // 10 MB

const loadedFaces = new Map<string, FontFace>();

/**
 * Inspect the leading magic bytes of a font buffer and return its format, or null if unsupported.
 */
export function detectFontFormat(bytes: Uint8Array): CustomFontFormat | null {
    if (!bytes || bytes.length < 4) return null;
    const b0 = bytes[0];
    const b1 = bytes[1];
    const b2 = bytes[2];
    const b3 = bytes[3];

    // WOFF2: 'wOF2' (0x77 0x4F 0x46 0x32)
    if (b0 === 0x77 && b1 === 0x4f && b2 === 0x46 && b3 === 0x32) return 'woff2';
    // WOFF: 'wOFF' (0x77 0x4F 0x46 0x46)
    if (b0 === 0x77 && b1 === 0x4f && b2 === 0x46 && b3 === 0x46) return 'woff';
    // OpenType CFF: 'OTTO' (0x4F 0x54 0x54 0x4F)
    if (b0 === 0x4f && b1 === 0x54 && b2 === 0x54 && b3 === 0x4f) return 'otf';
    // TrueType: 0x00 0x01 0x00 0x00 or 'true' (0x74 0x72 0x75 0x65) or 'typ1'
    if (
        (b0 === 0x00 && b1 === 0x01 && b2 === 0x00 && b3 === 0x00) ||
        (b0 === 0x74 && b1 === 0x72 && b2 === 0x75 && b3 === 0x65) ||
        (b0 === 0x74 && b1 === 0x79 && b2 === 0x70 && b3 === 0x31)
    ) {
        return 'ttf';
    }
    return null;
}

export function sanitizeFontDisplayName(filename: string): string {
    const base = String(filename || 'Custom Font')
        .split(/[/\\]/)
        .pop() || 'Custom Font';
    const stripped = base.replace(/\.(ttf|otf|woff2?)$/i, '').replace(/[_-]+/g, ' ').trim();
    return stripped.slice(0, 60) || 'Custom Font';
}

export function validateCustomFontPayload(
    name: string,
    bytes: Uint8Array
): { format: CustomFontFormat; displayName: string } {
    if (!bytes || bytes.length === 0) {
        throw new Error('Font file is empty.');
    }
    if (bytes.length > MAX_CUSTOM_FONT_BYTES) {
        throw new Error('Font file exceeds the 10 MB limit.');
    }
    const format = detectFontFormat(bytes);
    if (!format) {
        throw new Error('Unsupported font format. Please choose a valid .ttf, .otf, .woff, or .woff2 file.');
    }
    return {
        format,
        displayName: sanitizeFontDisplayName(name),
    };
}

function openFontDb(): Promise<IDBDatabase> {
    return new Promise((resolve, reject) => {
        if (typeof indexedDB === 'undefined') {
            reject(new Error('IndexedDB is unavailable in this environment.'));
            return;
        }
        const req = indexedDB.open(DB_NAME, 1);
        req.onupgradeneeded = () => {
            const db = req.result;
            if (!db.objectStoreNames.contains(STORE_NAME)) {
                db.createObjectStore(STORE_NAME, { keyPath: 'id' });
            }
        };
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error || new Error('Failed to open custom font database.'));
    });
}

async function registerFontFace(record: StoredFontRecord): Promise<void> {
    if (typeof document === 'undefined' || typeof FontFace === 'undefined') return;
    const existing = loadedFaces.get(record.id);
    if (existing) {
        try {
            document.fonts.delete(existing);
        } catch {
            // ignore
        }
        loadedFaces.delete(record.id);
    }

    const face = new FontFace(record.familyName, record.data.slice(0));
    await face.load();
    document.fonts.add(face);
    loadedFaces.set(record.id, face);
}

export async function importCustomFontFile(
    input: File | { name: string; bytes: Uint8Array }
): Promise<CustomFontMeta> {
    const rawName = input.name || 'Custom Font';
    const bytes = 'bytes' in input
        ? input.bytes
        : new Uint8Array(await input.arrayBuffer());

    const { format, displayName } = validateCustomFontPayload(rawName, bytes);

    const id = `font_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
    const familyName = `AudionCustom_${id}`;
    const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;

    const record: StoredFontRecord = {
        id,
        name: displayName,
        familyName,
        format,
        sizeBytes: bytes.byteLength,
        addedAt: Date.now(),
        data: buffer,
    };

    // Load the font first so corrupt font tables fail before persisting
    await registerFontFace(record);

    const db = await openFontDb();
    await new Promise<void>((resolve, reject) => {
        const tx = db.transaction(STORE_NAME, 'readwrite');
        tx.objectStore(STORE_NAME).put(record);
        tx.oncomplete = () => resolve();
        tx.onerror = () => reject(tx.error || new Error('Failed to save custom font.'));
    });
    db.close();

    const { data: _ignored, ...meta } = record;
    return meta;
}

export async function listCustomFonts(): Promise<CustomFontMeta[]> {
    if (typeof indexedDB === 'undefined') return [];
    try {
        const db = await openFontDb();
        const records = await new Promise<StoredFontRecord[]>((resolve, reject) => {
            const tx = db.transaction(STORE_NAME, 'readonly');
            const req = tx.objectStore(STORE_NAME).getAll();
            req.onsuccess = () => resolve(Array.isArray(req.result) ? req.result : []);
            req.onerror = () => reject(req.error || new Error('Failed to read custom fonts.'));
        });
        db.close();
        return records
            .map(({ data: _ignored, ...meta }) => meta)
            .sort((a, b) => b.addedAt - a.addedAt);
    } catch (err) {
        console.warn('[CustomFonts] Failed to list fonts:', err);
        return [];
    }
}

export async function hydrateCustomFonts(): Promise<CustomFontMeta[]> {
    if (typeof indexedDB === 'undefined') return [];
    try {
        const db = await openFontDb();
        const records = await new Promise<StoredFontRecord[]>((resolve, reject) => {
            const tx = db.transaction(STORE_NAME, 'readonly');
            const req = tx.objectStore(STORE_NAME).getAll();
            req.onsuccess = () => resolve(Array.isArray(req.result) ? req.result : []);
            req.onerror = () => reject(req.error || new Error('Failed to read custom fonts.'));
        });
        db.close();

        const loaded: CustomFontMeta[] = [];
        for (const rec of records) {
            try {
                await registerFontFace(rec);
                const { data: _ignored, ...meta } = rec;
                loaded.push(meta);
            } catch (err) {
                console.warn(`[CustomFonts] Failed to hydrate font "${rec.name}":`, err);
            }
        }
        return loaded.sort((a, b) => b.addedAt - a.addedAt);
    } catch (err) {
        console.warn('[CustomFonts] Failed to hydrate fonts:', err);
        return [];
    }
}

export async function deleteCustomFont(id: string): Promise<void> {
    const face = loadedFaces.get(id);
    if (face && typeof document !== 'undefined') {
        try {
            document.fonts.delete(face);
        } catch {
            // ignore
        }
        loadedFaces.delete(id);
    }
    if (typeof indexedDB === 'undefined') return;
    const db = await openFontDb();
    await new Promise<void>((resolve, reject) => {
        const tx = db.transaction(STORE_NAME, 'readwrite');
        tx.objectStore(STORE_NAME).delete(id);
        tx.oncomplete = () => resolve();
        tx.onerror = () => reject(tx.error || new Error('Failed to delete custom font.'));
    });
    db.close();
}
