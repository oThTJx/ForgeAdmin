import {
  DragOverlay,
  DndContext,
  KeyboardSensor,
  MeasuringStrategy,
  MouseSensor,
  TouchSensor,
  closestCenter,
  useSensor,
  useSensors,
  type DragEndEvent,
} from "@dnd-kit/core";
import {
  SortableContext,
  horizontalListSortingStrategy,
  sortableKeyboardCoordinates,
  useSortable,
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import {
  CloseOutlined,
  HomeOutlined,
  MoreOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { Dropdown, Tooltip } from "antd";
import type { MenuProps } from "antd";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { MenuIcon } from "@/ui/icon";
import { resolveI18n } from "@/core/i18n";
import { useTabActivePath, useTabs, type AppTab } from "@/runtime/tab-context";

function TabGlyph({ tab, isHome }: { tab: AppTab; isHome: boolean }) {
  if (tab.icon) {
    return <MenuIcon icon={tab.icon} className="fa-tab-icon" width={14} height={14} />;
  }
  if (isHome) {
    return <HomeOutlined aria-hidden className="fa-tab-icon" />;
  }
  return null;
}

function SortableTab({
  tab,
  index,
  active,
  closeLabel,
  onActivate,
  onClose,
  onKeyboardNavigate,
}: {
  tab: AppTab;
  index: number;
  active: boolean;
  closeLabel: string;
  onActivate: (path: string) => void;
  onClose: (path: string) => void;
  onKeyboardNavigate: (
    event: ReactKeyboardEvent<HTMLButtonElement>,
    index: number,
  ) => void;
}) {
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({
    id: tab.path,
    disabled: !tab.closable,
  });
  const { onKeyDown: onDragKeyDown, ...dragListeners } = listeners ?? {};
  const label = resolveI18n(tab.title_i18n, tab.title);
  const transformStyle = transform
    ? CSS.Transform.toString({ ...transform, y: 0, scaleX: 1, scaleY: 1 })
    : undefined;

  return (
    <div
      ref={setNodeRef}
      className={`fa-tab${active ? " is-active" : ""}${isDragging ? " is-tab-dragging" : ""}`}
      data-tab-path={tab.path}
      style={{
        transform: transformStyle,
        transition,
        zIndex: isDragging ? 4 : undefined,
        willChange: isDragging ? "transform" : undefined,
      }}
    >
      <button
        {...attributes}
        {...dragListeners}
        type="button"
        role="tab"
        aria-selected={active}
        aria-label={label}
        aria-disabled={undefined}
        aria-roledescription={tab.closable ? "sortable" : undefined}
        tabIndex={active ? 0 : -1}
        className="fa-tab-main"
        title={label}
        onClick={() => onActivate(tab.path)}
        onKeyDown={(event) => {
          onDragKeyDown?.(event);
          if (!event.defaultPrevented) onKeyboardNavigate(event, index);
        }}
      >
        <span className="fa-tab-label">
          <TabGlyph tab={tab} isHome={index === 0} />
          <span>{label}</span>
        </span>
        {tab.badgeText?.trim() ? (
          <span className="fa-tab-badge" aria-hidden>
            {tab.badgeText}
          </span>
        ) : tab.badgeDot ? (
          <span className="fa-tab-badge-dot" aria-hidden />
        ) : null}
      </button>
      {tab.closable ? (
        <button
          type="button"
          className="fa-tab-close"
          aria-label={`${closeLabel}: ${label}`}
          tabIndex={active ? 0 : -1}
          onClick={(event) => {
            event.stopPropagation();
            onClose(tab.path);
          }}
        >
          <CloseOutlined aria-hidden />
        </button>
      ) : null}
    </div>
  );
}

export function MultiTabs() {
  const {
    tabs: allTabs,
    openTab,
    closeTab,
    closeOthers,
    closeLeft,
    closeRight,
    closeAll,
    reorderTabs,
    refreshTab,
  } = useTabs();
  const active = useTabActivePath();
  const tabs = useMemo(
    () => allTabs.filter((tab) => !tab.hidden),
    [allTabs],
  );
  const { t } = useTranslation();
  const tabsRef = useRef<HTMLDivElement>(null);
  const railRef = useRef<HTMLDivElement>(null);
  const [dragTab, setDragTab] = useState<AppTab | null>(null);
  const [contextMenu, setContextMenu] = useState<{
    tab: AppTab;
    x: number;
    y: number;
  } | null>(null);
  // Mouse: small move starts reorder. Touch: long-press reorders; short swipe
  // scrolls the tab strip (PointerSensor would steal pan gestures).
  const sensors = useSensors(
    useSensor(MouseSensor, {
      activationConstraint: { distance: 10 },
    }),
    useSensor(TouchSensor, {
      activationConstraint: { delay: 320, tolerance: 10 },
    }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );

  useEffect(() => {
    // Keep the active tab discoverable after keyboard navigation, restored
    // sessions, reorder, or a route opened from outside the tab strip.
    const frame = window.requestAnimationFrame(() => {
      const activeTab =
        tabsRef.current?.querySelector<HTMLElement>(".fa-tab.is-active");
      activeTab?.scrollIntoView?.({ inline: "nearest", block: "nearest" });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [active, tabs.length]);

  useEffect(() => {
    const rail = railRef.current;
    if (!rail) return;

    // Mouse-wheel over an overflowing tab rail should move the rail, matching
    // the horizontal navigation model used by mainstream admin shells.
    const onWheel = (event: WheelEvent) => {
      const overflow = rail.scrollWidth - rail.clientWidth;
      if (overflow <= 1) return;
      if (Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return;
      event.preventDefault();
      const scale =
        event.deltaMode === WheelEvent.DOM_DELTA_LINE
          ? 16
          : event.deltaMode === WheelEvent.DOM_DELTA_PAGE
            ? rail.clientWidth
            : 1;
      rail.scrollLeft += event.deltaY * scale;
    };

    rail.addEventListener("wheel", onWheel, { passive: false });
    return () => rail.removeEventListener("wheel", onWheel);
  }, [tabs.length]);

  useEffect(() => {
    const root = tabsRef.current;
    if (!root) return;

    const onAuxClick = (event: MouseEvent) => {
      if (event.button !== 1) return;
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (target.closest(".fa-tab-tools")) return;
      const tabNode = target.closest<HTMLElement>(".fa-tab");
      if (!tabNode || !root.contains(tabNode)) return;
      const tab = tabs.find((item) => item.path === tabNode.dataset.tabPath);
      if (!tab?.closable) return;
      event.preventDefault();
      closeTab(tab.path);
    };

    root.addEventListener("auxclick", onAuxClick);
    return () => root.removeEventListener("auxclick", onAuxClick);
  }, [closeTab, tabs]);

  useEffect(() => {
    const root = tabsRef.current;
    if (!root) return;
    const onContextMenu = (event: MouseEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (target.closest(".fa-tab-tools")) return;
      const tabNode = target.closest<HTMLElement>(".fa-tab");
      if (!tabNode || !root.contains(tabNode)) return;
      const tab = tabs.find((item) => item.path === tabNode.dataset.tabPath);
      if (!tab) return;
      event.preventDefault();
      setContextMenu({ tab, x: event.clientX, y: event.clientY });
    };
    root.addEventListener("contextmenu", onContextMenu);
    return () => root.removeEventListener("contextmenu", onContextMenu);
  }, [tabs]);

  useEffect(() => {
    if (!contextMenu) return;
    const dismissOutside = (event: PointerEvent) => {
      const target = event.target;
      if (target instanceof Element && target.closest(".ant-dropdown")) return;
      setContextMenu(null);
    };
    const dismissOnKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setContextMenu(null);
    };
    const dismissOnScroll = (event: Event) => {
      const target = event.target;
      if (target instanceof Element && target.closest(".ant-dropdown")) return;
      setContextMenu(null);
    };
    const dismissOnResize = () => setContextMenu(null);
    document.addEventListener("pointerdown", dismissOutside, true);
    document.addEventListener("keydown", dismissOnKey, true);
    document.addEventListener("scroll", dismissOnScroll, true);
    window.addEventListener("resize", dismissOnResize);
    return () => {
      document.removeEventListener("pointerdown", dismissOutside, true);
      document.removeEventListener("keydown", dismissOnKey, true);
      document.removeEventListener("scroll", dismissOnScroll, true);
      window.removeEventListener("resize", dismissOnResize);
    };
  }, [contextMenu]);

  useEffect(() => {
    setContextMenu(null);
  }, [active]);

  const onKeyboardNavigate = useCallback(
    (event: ReactKeyboardEvent<HTMLButtonElement>, index: number) => {
      if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) {
        return;
      }
      event.preventDefault();
      let nextIndex = index;
      if (event.key === "Home") nextIndex = 0;
      if (event.key === "End") nextIndex = tabs.length - 1;
      if (event.key === "ArrowLeft") {
        nextIndex = (index - 1 + tabs.length) % tabs.length;
      }
      if (event.key === "ArrowRight") {
        nextIndex = (index + 1) % tabs.length;
      }
      const next = tabs[nextIndex];
      if (!next) return;
      const nextButton =
        tabsRef.current?.querySelectorAll<HTMLButtonElement>(".fa-tab-main")[
          nextIndex
        ];
      nextButton?.focus({ preventScroll: true });
      nextButton?.scrollIntoView?.({ inline: "nearest", block: "nearest" });
      setContextMenu(null);
      openTab(next.path);
    },
    [openTab, tabs],
  );

  if (!tabs.length) return null;

  const onDragEnd = (event: DragEndEvent) => {
    const { active: dragActive, over } = event;
    if (!over || dragActive.id === over.id) return;
    reorderTabs(String(dragActive.id), String(over.id));
  };

  const menuFor = (tab: AppTab): MenuProps["items"] => {
    const index = tabs.findIndex((item) => item.path === tab.path);
    const hasOtherClosable = tabs.some((item) => item.closable && item.path !== tab.path);
    return [
      {
        key: "refresh",
        icon: <ReloadOutlined />,
        label: t("tabs.refresh"),
        onClick: () => refreshTab(tab.path),
      },
      { type: "divider" },
      {
        key: "close",
        label: t("common.close"),
        disabled: !tab.closable,
        onClick: () => closeTab(tab.path),
      },
      {
        key: "left",
        label: t("tabs.closeLeft"),
        disabled: index <= 0 || tabs.slice(0, index).every((item) => !item.closable),
        onClick: () => closeLeft(tab.path),
      },
      {
        key: "right",
        label: t("tabs.closeRight"),
        disabled: index < 0 || index >= tabs.length - 1,
        onClick: () => closeRight(tab.path),
      },
      {
        key: "others",
        label: t("common.closeOthers"),
        disabled: !hasOtherClosable,
        onClick: () => closeOthers(tab.path),
      },
      {
        key: "all",
        label: t("common.closeAll"),
        disabled: !tabs.some((item) => item.closable),
        onClick: () => closeAll(),
      },
    ];
  };

  const activeTab = tabs.find((tab) => tab.path === active);
  const dragIndex = dragTab ? tabs.findIndex((tab) => tab.path === dragTab.path) : -1;
  const tabTools = (
    <div className="fa-tab-tools" aria-label={t("tabs.actions")}>
      <Tooltip title={t("tabs.refresh")}>
        <button
          type="button"
          className="fa-tab-tool"
          aria-label={t("tabs.refresh")}
          onClick={() => refreshTab(active)}
        >
          <ReloadOutlined aria-hidden />
        </button>
      </Tooltip>
      <Dropdown
        trigger={["click"]}
        placement="bottomRight"
        disabled={!activeTab}
        menu={{ items: activeTab ? menuFor(activeTab) : [] }}
      >
        <button
          type="button"
          className="fa-tab-tool"
          aria-label={t("tabs.actions")}
          aria-haspopup="menu"
        >
          <MoreOutlined aria-hidden />
        </button>
      </Dropdown>
    </div>
  );

  return (
    <div className="fa-multi-tabs" ref={tabsRef}>
      <DndContext
        sensors={sensors}
        collisionDetection={closestCenter}
        measuring={{ droppable: { strategy: MeasuringStrategy.WhileDragging } }}
        onDragStart={(event) => {
          setContextMenu(null);
          setDragTab(tabs.find((tab) => tab.path === event.active.id) ?? null);
        }}
        onDragCancel={() => setDragTab(null)}
        onDragEnd={(event) => {
          onDragEnd(event);
          setDragTab(null);
        }}
      >
        <div className="fa-tab-bar">
          <div className="fa-tab-rail" ref={railRef}>
            <div
              className="fa-tab-list"
              role="tablist"
              aria-label={t("command.openTabs")}
              aria-orientation="horizontal"
            >
              <SortableContext
                items={tabs.map((tab) => tab.path)}
                strategy={horizontalListSortingStrategy}
              >
                {tabs.map((tab, index) => (
                  <SortableTab
                    key={tab.path}
                    tab={tab}
                    index={index}
                    active={tab.path === active}
                    closeLabel={t("common.close")}
                    onActivate={(path) => {
                      setContextMenu(null);
                      openTab(path);
                    }}
                    onClose={closeTab}
                    onKeyboardNavigate={onKeyboardNavigate}
                  />
                ))}
              </SortableContext>
            </div>
          </div>
          {tabTools}
        </div>
        {createPortal(
          <DragOverlay
            dropAnimation={{
              duration: 160,
              easing: "cubic-bezier(0.16, 1, 0.3, 1)",
            }}
          >
            {dragTab ? (
              <div className="fa-tab-drag-preview" aria-hidden>
                <TabGlyph tab={dragTab} isHome={dragIndex === 0} />
                <span>{resolveI18n(dragTab.title_i18n, dragTab.title)}</span>
                {dragTab.badgeText?.trim() ? (
                  <span className="fa-tab-badge">{dragTab.badgeText}</span>
                ) : dragTab.badgeDot ? (
                  <span className="fa-tab-badge-dot" />
                ) : null}
                {dragTab.closable ? <CloseOutlined /> : null}
              </div>
            ) : null}
          </DragOverlay>,
          document.body,
        )}
      </DndContext>
      {contextMenu
        ? createPortal(
            <Dropdown
              open
              trigger={[]}
              placement="bottomLeft"
              menu={{
                items: menuFor(contextMenu.tab),
                onClick: () => setContextMenu(null),
              }}
              onOpenChange={(open) => {
                if (!open) setContextMenu(null);
              }}
            >
              <span
                className="fa-tab-context-anchor"
                aria-hidden
                style={{ left: contextMenu.x, top: contextMenu.y }}
              />
            </Dropdown>,
            document.body,
          )
        : null}
    </div>
  );
}
