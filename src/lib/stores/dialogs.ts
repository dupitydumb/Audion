import { writable } from 'svelte/store';

export interface ConfirmOptions {
    title?: string;
    confirmLabel?: string;
    cancelLabel?: string;
    danger?: boolean;
    secondaryLabel?: string;
}

export type DeleteConfirmChoice = 'cancel' | 'library-only' | 'trash';

export interface ConfirmDialogState {
    visible: boolean;
    message: string;
    title: string;
    confirmLabel: string;
    cancelLabel: string;
    secondaryLabel: string | null;
    danger: boolean;
    resolve: ((value: boolean) => void) | null;
    resolveChoice: ((value: DeleteConfirmChoice) => void) | null;
}

const initialConfirmState: ConfirmDialogState = {
    visible: false,
    message: '',
    title: 'Confirm Action',
    confirmLabel: 'Confirm',
    cancelLabel: 'Cancel',
    secondaryLabel: null,
    danger: false,
    resolve: null,
    resolveChoice: null
};

export const confirmDialogStore = writable<ConfirmDialogState>(initialConfirmState);

export function confirm(message: string, options: ConfirmOptions = {}): Promise<boolean> {
    return new Promise((resolve) => {
        confirmDialogStore.set({
            visible: true,
            message,
            title: options.title || 'Confirm Action',
            confirmLabel: options.confirmLabel || 'Confirm',
            cancelLabel: options.cancelLabel || 'Cancel',
            secondaryLabel: options.secondaryLabel ?? null,
            danger: options.danger || false,
            resolve,
            resolveChoice: null
        });
    });
}

export function confirmDelete(
    message: string,
    options: Omit<ConfirmOptions, 'danger'> & { allowLibraryOnly?: boolean } = {}
): Promise<DeleteConfirmChoice> {
    return new Promise((resolveChoice) => {
        confirmDialogStore.set({
            visible: true,
            message,
            title: options.title || 'Move to Trash',
            confirmLabel: options.confirmLabel || 'Move to Trash',
            cancelLabel: options.cancelLabel || 'Cancel',
            secondaryLabel: options.allowLibraryOnly === false ? null : (options.secondaryLabel || 'Remove from Library Only'),
            danger: true,
            resolve: null,
            resolveChoice
        });
    });
}

export function closeConfirmDialog(result: boolean | DeleteConfirmChoice) {
    confirmDialogStore.update(state => {
        if (state.resolveChoice) {
            const choice: DeleteConfirmChoice =
                typeof result === 'string' ? result : result ? 'trash' : 'cancel';
            state.resolveChoice(choice);
        } else if (state.resolve) {
            state.resolve(result === true || result === 'trash');
        }
        return {
            ...initialConfirmState,
            visible: false
        };
    });
}

export interface PromptOptions {
    title?: string;
    placeholder?: string;
    confirmLabel?: string;
    cancelLabel?: string;
    initialValue?: string;
}

export interface PromptDialogState {
    visible: boolean;
    message: string;
    title: string;
    placeholder: string;
    confirmLabel: string;
    cancelLabel: string;
    value: string;
    resolve: ((value: string | null) => void) | null;
}

const initialPromptState: PromptDialogState = {
    visible: false,
    message: '',
    title: 'Enter Value',
    placeholder: '',
    confirmLabel: 'OK',
    cancelLabel: 'Cancel',
    value: '',
    resolve: null
};

export const promptDialogStore = writable<PromptDialogState>(initialPromptState);

export function prompt(message: string, options: PromptOptions = {}): Promise<string | null> {
    return new Promise((resolve) => {
        promptDialogStore.set({
            visible: true,
            message,
            title: options.title || 'Enter Value',
            placeholder: options.placeholder || '',
            confirmLabel: options.confirmLabel || 'OK',
            cancelLabel: options.cancelLabel || 'Cancel',
            value: options.initialValue || '',
            resolve
        });
    });
}

export function closePromptDialog(result: string | null) {
    promptDialogStore.update(state => {
        if (state.resolve) {
            state.resolve(result);
        }
        return {
            ...initialPromptState,
            visible: false
        };
    });
}
