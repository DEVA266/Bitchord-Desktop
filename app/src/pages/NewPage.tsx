import { PageHeader } from '@/components/PageHeader';
import { Shelves, ShelfTitle, ShelfScroller } from '@/components/music/ShelfView';
import { SquareLockup } from '@/components/music/Lockups';
import { LoadError, NeedsExtension } from '@/components/music/States';
import { useExplore, useHome, useLibrary, useSignedIn, useYouTubeReady } from '@/data/music/queries';
import { NewSkeleton } from '@/skeletons/PageSkeletons';
import { shelfSection } from '@/components/shelf';

/**
 * New & Personalized: when signed in, surfaces relatable mixes ("Made for You")
 * and personalized recommendations/new releases from the user's own YouTube Music
 * account instead of generic unpersonalized Explore charts.
 */
export default function NewPage() {
  const { missing } = useYouTubeReady();
  const signedIn = useSignedIn();
  const home = useHome();
  const madeForYou = useLibrary('made-for-you');
  const explore = useExplore();

  if (missing) {
    return (
      <>
        <PageHeader title="New" />
        <NeedsExtension />
      </>
    );
  }

  if (signedIn) {
    if (home.isError && !home.data && madeForYou.isError && !madeForYou.data) {
      return (
        <>
          <PageHeader title="New" />
          <LoadError error={home.error} onRetry={() => void home.refetch()} />
        </>
      );
    }
    if (!home.data && !madeForYou.data) return <NewSkeleton />;

    const mixes = madeForYou.data?.pages.flatMap((p) => p.data.grid) ?? [];
    const personalShelves = (home.data?.pages.flatMap((p) => p.data) ?? []).filter(
      (s) => s.title.trim().toLowerCase() !== 'recently played',
    );

    return (
      <>
        <PageHeader title="New" />
        {mixes.length > 0 && (
          <section className={shelfSection} aria-label="Made for You">
            <ShelfTitle title="Made for You" to="/library/made-for-you" />
            <ShelfScroller key={mixes.length} kind="square">
              {mixes.map((item, i) => (
                <li key={`${item.id}-${i}`}>
                  <SquareLockup item={item} />
                </li>
              ))}
            </ShelfScroller>
          </section>
        )}
        <Shelves shelves={personalShelves} />
      </>
    );
  }

  if (explore.isError) {
    return (
      <>
        <PageHeader title="New" />
        <LoadError error={explore.error} onRetry={() => void explore.refetch()} />
      </>
    );
  }
  if (!explore.data) return <NewSkeleton />;
  return (
    <>
      <PageHeader title="New" />
      <Shelves shelves={explore.data} />
    </>
  );
}
