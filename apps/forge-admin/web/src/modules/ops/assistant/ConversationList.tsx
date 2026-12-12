import { DeleteOutlined, EditOutlined, PlusOutlined } from "@ant-design/icons";
import { Button, Dropdown, Listy, Typography } from "antd";
import type { MenuProps } from "antd";
import type { AssistantThreadSummary } from "./types";

export type ConversationListProps = {
  items: AssistantThreadSummary[];
  selectedId: string | null;
  titleLabel: string;
  untitledLabel: string;
  emptyLabel: string;
  newLabel: string;
  renameLabel: string;
  deleteLabel: string;
  onSelect: (conversationId: string) => void;
  onCreate: () => void;
  onRename: (conversationId: string, currentSummary: string) => void;
  onDelete: (conversationId: string) => void;
};

export function ConversationList({
  items,
  selectedId,
  titleLabel,
  untitledLabel,
  emptyLabel,
  newLabel,
  renameLabel,
  deleteLabel,
  onSelect,
  onCreate,
  onRename,
  onDelete,
}: ConversationListProps) {
  return (
    <div data-testid="assistant-conversation-list" style={{ width: 240, flexShrink: 0 }}>
      <div
        style={{
          display: "flex",
          justifyContent: "space-between",
          alignItems: "center",
          marginBottom: 8,
        }}
      >
        <Typography.Text strong>{titleLabel}</Typography.Text>
        <Button
          type="text"
          size="small"
          icon={<PlusOutlined />}
          onClick={onCreate}
          data-testid="assistant-conversation-new"
          aria-label={newLabel}
        >
          {newLabel}
        </Button>
      </div>
      {items.length === 0 ? (
        <Typography.Text type="secondary">{emptyLabel}</Typography.Text>
      ) : (
        <Listy
          items={items}
          rowKey="conversation_id"
          itemRender={(item) => {
            const selected = item.conversation_id === selectedId;
            const title = item.summary.trim() || untitledLabel;
            const menu: MenuProps = {
              items: [
                {
                  key: "rename",
                  icon: <EditOutlined />,
                  label: renameLabel,
                  onClick: () => onRename(item.conversation_id, item.summary),
                },
                {
                  key: "delete",
                  icon: <DeleteOutlined />,
                  danger: true,
                  label: deleteLabel,
                  onClick: () => onDelete(item.conversation_id),
                },
              ],
            };
            return (
              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 8,
                  padding: "6px 8px",
                  cursor: "pointer",
                  background: selected ? "rgba(0,0,0,0.04)" : undefined,
                  borderRadius: 4,
                }}
                onClick={() => onSelect(item.conversation_id)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" || event.key === " ") {
                    event.preventDefault();
                    onSelect(item.conversation_id);
                  }
                }}
                role="button"
                tabIndex={0}
                aria-pressed={selected}
              >
                <Typography.Text ellipsis style={{ maxWidth: 160 }} title={title}>
                  {title}
                </Typography.Text>
                <Dropdown menu={menu} trigger={["click"]}>
                  <Button
                    type="text"
                    size="small"
                    onClick={(e) => e.stopPropagation()}
                    data-testid={`assistant-conversation-menu-${item.conversation_id}`}
                    aria-label="more"
                  >
                    ···
                  </Button>
                </Dropdown>
              </div>
            );
          }}
        />
      )}
    </div>
  );
}
