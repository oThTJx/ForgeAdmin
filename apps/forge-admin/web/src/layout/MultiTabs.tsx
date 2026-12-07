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
import { Dropdown, Tabs, Tooltip } from "antd";
import type { MenuProps } from "antd";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { resolveI18n } from "../i18n";
import { useTabs, type AppTab } from "../tab-context";

function SortableTabLabel({
  tab,
  children,
}: {
  tab: AppTab;
  children: ReactNode;
}) {
  const {
    attributes,
    listeners,
    setNodeRef,
    setActivatorNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({
    id: tab.path,
    disabled: !tab.closable,
  });
  const tabNode = useRef<HTMLElement | null>(null);
  const bindTabNode = useCallback(
    (node: HTMLSpanElement | null) => {
      const parent = node?.closest<HTMLElement>(".ant-tabs-tab") ?? null;
      tabNode.current = parent;
      setActivatorNodeRef(node);
      setNodeRef(parent);
    },
    [setActivatorNodeRef, setNodeRef],
  );

  useEffect(() => {
    const node = tabNode.current;
    if (!node) return;
    node.style.transform =
      (transform
        ? CSS.Transform.toString({ ...transform, y: 0, scaleX: 1, scaleY: 1 })
        : "") ?? "";
    node.style.transition = transition ?? "";
    node.style.zIndex = isDragging ? "4" : "";
    node.style.willChange = isDragging ? "transform" : "";
    node.classList.toggle("is-tab-dragging", isDragging);
  }, [isDragging, transform, transition]);

  return (
    <span
      ref={bindTabNode}
      className="fa-tab-drag-handle"
      data-draggable={tab.closable ? "true" : "false"}
      {...attributes}
      {...listeners}
    >
      {children}
    </span>
  );
}

export function MultiTabs() {
  const {
    tabs,
    active,
    openTab,
    closeTab,
    closeOthers,
    closeLeft,
    closeRight,
    closeAll,
    reorderTabs,
    refreshTab,
  } = useTabs();
  const { t } = useTranslation();
  const tabsRef = useRef<HTMLDivElement>(null);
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
        tabsRef.current?.querySelector<HTMLElement>(".ant-tabs-tab-active");
      activeTab?.scrollIntoView?.({ inline: "nearest", block: "nearest" });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [active, tabs.length]);

  useEffect(() => {
    const root = tabsRef.current;
    if (!root) return;
    const navWrap = root.querySelector<HTMLElement>(".ant-tabs-nav-wrap");
    if (!navWrap) return;

    // Mouse-wheel over an overflowing tab rail should move the rail, matching
    // the horizontal navigation model used by mainstream admin shells.
    const onWheel = (event: WheelEvent) => {
      const overflow = navWrap.scrollWidth - navWrap.clientWidth;
      if (overflow <= 1) return;
      if (Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return;
      event.preventDefault();
      const scale =
        event.deltaMode === WheelEvent.DOM_DELTA_LINE
          ? 16
          : event.deltaMode === WheelEvent.DOM_DELTA_PAGE
            ? navWrap.clientWidth
            : 1;
      navWrap.scrollLeft += event.deltaY * scale;
    };

    // Ant Design's onTabClick is backed by a primary click. Middle-click needs
    // auxclick to reliably close a tab without activating it first.
    const onAuxClick = (event: MouseEvent) => {
      if (event.button !== 1) return;
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (target.closest(".fa-tab-tools, .ant-tabs-nav-operations")) return;
      const tabNode = target.closest<HTMLElement>(".ant-tabs-tab");
      if (!tabNode || !root.contains(tabNode)) return;
      const tab = tabs.find((item) => item.path === tabNode.dataset.nodeKey);
      if (!tab?.closable) return;
      event.preventDefault();
      closeTab(tab.path);
    };

    navWrap.addEventListener("wheel", onWheel, { passive: false });
    root.addEventListener("auxclick", onAuxClick);
    return () => {
      navWrap.removeEventListener("wheel", onWheel);
      root.removeEventListener("auxclick", onAuxClick);
    };
  }, [closeTab, tabs]);

  useEffect(() => {
    const root = tabsRef.current;
    if (!root) return;
    const onContextMenu = (event: MouseEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (target.closest(".fa-tab-tools, .ant-tabs-nav-operations")) return;
      const tabNode = target.closest<HTMLElement>(".ant-tabs-tab");
      if (!tabNode || !root.contains(tabNode)) return;
      const tab = tabs.find((item) => item.path === tabNode.dataset.nodeKey);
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
        <SortableContext items={tabs.map((tab) => tab.path)} strategy={horizontalListSortingStrategy}>
          <Tabs
            type="editable-card"
            hideAdd
            size="small"
            tabBarGutter={2}
            tabBarExtraContent={tabTools}
            removeIcon={<CloseOutlined />}
            activeKey={active}
            onChange={(key) => {
              setContextMenu(null);
              openTab(key);
            }}
            onTabClick={() => {
              setContextMenu(null);
            }}
            onEdit={(key, action) => {
              if (action === "remove" && typeof key === "string") closeTab(key);
            }}
              items={tabs.map((tab, index) => {
              const label = resolveI18n(tab.title_i18n, tab.title);
              return {
                key: tab.path,
                label: (
                  <SortableTabLabel tab={tab}>
                    <span className="fa-tab-label" title={label}>
                      {index === 0 ? <HomeOutlined aria-hidden /> : null}
                      <span>{label}</span>
                    </span>
                  </SortableTabLabel>
                ),
                closable: tab.closable,
              };
            })}
          />
        </SortableContext>
        {createPortal(
          <DragOverlay
            dropAnimation={{
              duration: 160,
              easing: "cubic-bezier(0.16, 1, 0.3, 1)",
            }}
          >
            {dragTab ? (
              <div className="fa-tab-drag-preview" aria-hidden>
                {dragIndex === 0 ? <HomeOutlined /> : null}
                <span>{resolveI18n(dragTab.title_i18n, dragTab.title)}</span>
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
