import type { CSSProperties, ReactNode } from "react";
import { DndContext, PointerSensor, closestCenter, useSensor, useSensors, type DragEndEvent } from "@dnd-kit/core";
import { SortableContext, horizontalListSortingStrategy, useSortable, verticalListSortingStrategy } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";

/** A row of tabs (or a `vertical` list) that can be reordered by dragging; clicks (under 5 px of movement) still go through. */
export function SortableStrip({ ids, onMove, vertical = false, children }: { ids: string[]; onMove: (from: number, to: number) => void; vertical?: boolean; children: ReactNode }) {
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 5 } }));

  function onDragEnd({ active, over }: DragEndEvent) {
    if (!over || active.id === over.id) return;
    const from = ids.indexOf(String(active.id));
    const to = ids.indexOf(String(over.id));
    if (from >= 0 && to >= 0) onMove(from, to);
  }

  return (
    <DndContext sensors={sensors} collisionDetection={closestCenter} onDragEnd={onDragEnd}>
      <SortableContext items={ids} strategy={vertical ? verticalListSortingStrategy : horizontalListSortingStrategy}>
        {children}
      </SortableContext>
    </DndContext>
  );
}

/** Props for one draggable item of a `SortableStrip`: spread `attributes` and `listeners` on it. */
export function useSortableItem(id: string, vertical = false) {
  const { setNodeRef, attributes, listeners, transform, transition, isDragging } = useSortable({ id });
  const style: CSSProperties = {
    // Tabs only slide sideways, and list items up and down.
    transform: CSS.Translate.toString(transform ? { ...transform, ...(vertical ? { x: 0 } : { y: 0 }) } : null),
    transition,
    position: "relative",
    zIndex: isDragging ? 2 : undefined,
    opacity: isDragging ? 0.85 : undefined,
  };
  // The strip sets its own roles (tab), so drop the button role dnd-kit adds.
  const { role: _role, ...rest } = attributes;
  return { ref: setNodeRef, style, attributes: rest, listeners, dragging: isDragging };
}
