import { type ComponentType, type ReactNode, useLayoutEffect, useState } from "react";
import { t } from "../i18n";
import { toast } from "../state";

type View<P> = { default: ComponentType<P> };
export type LoadView<P> = () => Promise<View<P>>;

/**
 * Load a local panel on first use. Suspense's fallback can stay on screen
 * for ~300 ms even when the chunk arrives in 5 ms. Publish it as soon as
 * it's available. Closing a panel during the import must not reopen it.
 */
export function onDemand<P extends object>(load: LoadView<P>, options: {
  fallback?: () => ReactNode;
  onFailure?: () => void;
} = {}) {
  let cached: View<P> | undefined;
  let pending: Promise<View<P>> | undefined;
  return function OnDemand(props: P) {
    const [view, show] = useState<View<P> | null | undefined>(() => cached);
    useLayoutEffect(() => {
      if (view !== undefined) return;
      let current = true;
      pending ??= load();
      pending.then((module) => {
        cached = module;
        if (current) show(module);
      }, () => {
        pending = undefined;
        if (!current) return;
        if (options.onFailure) {
          options.onFailure();
          toast(t("view.loadFailed"), true);
        } else show(null);
      });
      return () => { current = false; };
    }, [view]);
    if (view === null) return <div className="empty" role="alert">{t("view.loadFailed")}</div>;
    const Component = view?.default;
    return Component ? <Component {...props} /> : options.fallback?.() ?? null;
  };
}
