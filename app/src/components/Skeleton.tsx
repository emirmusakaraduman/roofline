/** Veri yüklenirken içerik iskeleti (shimmer). */
export default function Skeleton({ label }: { label: string }) {
  return (
    <div className="skeleton" role="status" aria-label={label}>
      <div className="sk"><div /><div /><div /></div>
    </div>
  );
}
