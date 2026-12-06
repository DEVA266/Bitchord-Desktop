import type { ReactNode } from 'react';
import { BackButton } from './BackButton';

/** The page title row (report §1, `.header-nav`), with a way back on sub-pages. */
export function PageHeader({
  title,
  back = false,
  fallback,
  actions,
}: {
  title: string;
  back?: boolean;
  fallback?: string;
  actions?: ReactNode;
}) {
  return (
    <div className="mx-(--body-gutter) pt-8">
      <div className="flex items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          {back && <BackButton fallback={fallback} />}
          <h1 className="min-w-0 truncate type-header-emphasized">{title}</h1>
        </div>
        {actions && <div className="flex shrink-0 items-center gap-2">{actions}</div>}
      </div>
    </div>
  );
}
