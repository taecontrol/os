import {
    AlertDialog,
    AlertDialogBackdrop,
    AlertDialogClose,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogTitle,
} from '@ui-sdk/react/alert-dialog';
import { Dialog, DialogBackdrop, DialogContent } from '@ui-sdk/react/dialog';
import type { ReactNode } from 'react';
import { useMedia } from './list-motion';
import { muted } from './ui';

export function ResponsiveSheet({
    open,
    onOpenChange,
    onClosed,
    children,
}: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onClosed?: () => void;
    children: ReactNode;
}) {
    const centered = useMedia('(min-width: 768px), (prefers-reduced-motion: reduce)');
    return (
        <Dialog
            open={open}
            presentation={centered ? 'dialog' : 'sheet'}
            onOpenChange={onOpenChange}
            onOpenChangeComplete={(next) => !next && onClosed?.()}
        >
            <DialogBackdrop data-fade={centered ? '' : undefined} className="fixed inset-0 bg-black/30" />
            <DialogContent
                initialFocus="content"
                className="flex max-h-[calc(100dvh-24px)] flex-col bg-neutral-50 outline-none data-[presentation=dialog]:fixed data-[presentation=dialog]:top-1/2 data-[presentation=dialog]:left-1/2 data-[presentation=dialog]:w-[min(424px,calc(100vw-24px))] data-[presentation=dialog]:-translate-x-1/2 data-[presentation=dialog]:-translate-y-1/2 data-[presentation=dialog]:rounded-[18px] data-[presentation=dialog]:pt-2 data-[presentation=dialog]:pb-4 data-[presentation=dialog]:ring-1 data-[presentation=dialog]:ring-black/[0.08] data-[presentation=sheet]:w-full data-[presentation=sheet]:rounded-t-[16px] data-[presentation=sheet]:pt-2 data-[presentation=sheet]:pb-[calc(var(--safe-bottom)+16px)] dark:bg-neutral-900 dark:data-[presentation=dialog]:ring-white/[0.08]"
            >
                {centered ? null : (
                    <div
                        aria-hidden="true"
                        className="mx-auto h-1 w-9 rounded-full bg-neutral-300 dark:bg-neutral-700"
                    />
                )}
                <div
                    inert={!open}
                    aria-hidden={!open || undefined}
                    className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 md:px-6"
                >
                    {children}
                </div>
            </DialogContent>
        </Dialog>
    );
}

export function ConfirmAlert({
    open,
    onOpenChange,
    onClosed,
    title,
    description,
    confirmLabel,
    onConfirm,
    finalFocus,
}: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onClosed?: () => void;
    title: ReactNode;
    description: ReactNode;
    confirmLabel: string;
    onConfirm: () => void;
    finalFocus?: () => HTMLElement | null;
}) {
    return (
        <AlertDialog
            open={open}
            onOpenChange={onOpenChange}
            onOpenChangeComplete={onClosed ? (next) => !next && onClosed() : undefined}
        >
            <AlertDialogBackdrop className="fixed inset-0 bg-black/40" />
            <AlertDialogContent
                finalFocus={finalFocus}
                className="fixed top-1/2 left-1/2 w-[min(300px,calc(100vw-32px))] -translate-x-1/2 -translate-y-1/2 overflow-hidden rounded-[14px] bg-white text-center shadow-[0_20px_50px_-12px_oklch(0_0_0/0.35)] dark:bg-neutral-900 dark:ring-1 dark:ring-white/[0.08]"
            >
                <div className="px-5 pt-5 pb-4">
                    <AlertDialogTitle className="text-[17px] leading-[22px] font-semibold text-balance [overflow-wrap:anywhere]">
                        {title}
                    </AlertDialogTitle>
                    <AlertDialogDescription
                        className={`mt-1.5 text-[14px] leading-[19px] text-pretty [overflow-wrap:anywhere] ${muted}`}
                    >
                        {description}
                    </AlertDialogDescription>
                </div>
                <div className="grid grid-cols-2 border-t border-neutral-200 dark:border-neutral-800">
                    <AlertDialogClose className="h-12 text-[17px] text-neutral-900 outline-none hover:bg-neutral-50 focus-visible:bg-neutral-100 dark:text-neutral-100 dark:hover:bg-neutral-800 dark:focus-visible:bg-neutral-800">
                        Cancel
                    </AlertDialogClose>
                    <AlertDialogClose
                        value="confirm"
                        onClick={onConfirm}
                        className="h-12 border-l border-neutral-200 text-[17px] font-semibold text-danger outline-none hover:bg-neutral-50 focus-visible:bg-neutral-100 dark:border-neutral-800 dark:text-danger-dark dark:hover:bg-neutral-800 dark:focus-visible:bg-neutral-800"
                    >
                        {confirmLabel}
                    </AlertDialogClose>
                </div>
            </AlertDialogContent>
        </AlertDialog>
    );
}
