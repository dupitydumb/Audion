import { saveImageToGallery } from '$lib/api/tauri';
import { addToast } from '$lib/stores/toast';

export interface ShareCardSaveOptions {
    canvas: HTMLCanvasElement | null | undefined;
    fileName: string;
    cardLabel: string;
    logTag: string;
}

export interface ShareCardShareOptions {
    canvas: HTMLCanvasElement | null | undefined;
    shareFileName: string;
    title: string;
    text: string;
    logTag: string;
    fallbackCopy: () => Promise<void>;
}

export function sanitizeCardFileNamePart(value: string | null | undefined, fallback: string): string {
    return (value || fallback).replace(/[\\/:*?"<>|]/g, '_');
}

export async function getCanvasPngBlob(canvas: HTMLCanvasElement | null | undefined): Promise<Blob | null> {
    if (!canvas) return null;
    return new Promise((resolve) => {
        canvas.toBlob((blob) => resolve(blob), 'image/png');
    });
}

export async function saveShareCardImage(options: ShareCardSaveOptions): Promise<void> {
    const { canvas, fileName, cardLabel, logTag } = options;
    if (!canvas) return;
    try {
        const dataUrl = canvas.toDataURL('image/png');
        const base64Data = dataUrl.split(',')[1];

        try {
            await saveImageToGallery(base64Data, fileName);
            addToast(`${cardLabel} saved to gallery!`, 'success');
        } catch (err) {
            console.warn(`[${logTag}] Gallery save failed, falling back to download:`, err);
            const link = document.createElement('a');
            link.download = fileName;
            link.href = dataUrl;
            document.body.appendChild(link);
            link.click();
            link.remove();
            addToast(`${cardLabel} downloaded!`, 'success');
        }
    } catch (err) {
        console.error(`[${logTag}] Image export failed:`, err);
        addToast(`Failed to export ${cardLabel.toLowerCase()}`, 'error');
    }
}

export async function copyShareCardImage(options: ShareCardSaveOptions): Promise<void> {
    const { canvas, cardLabel, logTag } = options;
    try {
        const blob = await getCanvasPngBlob(canvas);
        if (!blob) throw new Error('Canvas render failed');

        if (navigator.clipboard && (window as any).ClipboardItem) {
            await navigator.clipboard.write([
                new (window as any).ClipboardItem({ 'image/png': blob }),
            ]);
            addToast(`${cardLabel} copied to clipboard!`, 'success');
        } else {
            await saveShareCardImage(options);
        }
    } catch (err) {
        console.error(`[${logTag}] Clipboard copy failed:`, err);
        await saveShareCardImage(options);
    }
}

export async function nativeShareCardImage(options: ShareCardShareOptions): Promise<void> {
    const { canvas, shareFileName, title, text, logTag, fallbackCopy } = options;
    try {
        const blob = await getCanvasPngBlob(canvas);
        if (!blob) return;
        const file = new File([blob], shareFileName, { type: 'image/png' });

        if (navigator.canShare && navigator.canShare({ files: [file] })) {
            await navigator.share({
                files: [file],
                title,
                text,
            });
        } else {
            await fallbackCopy();
        }
    } catch (err) {
        console.warn(`[${logTag}] Native share aborted or failed:`, err);
    }
}
