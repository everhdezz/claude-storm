import { Badge, Group, Text } from "@mantine/core";
import { IconDeviceLaptop, IconServer } from "@tabler/icons-react";
import { statusBadge } from "../remote/ServersPane";
import type { ProjectGroup } from "./useProjects";

/** Category title in the project lists: the machine and, for servers, its connection. */
export function ProjectGroupHeader({ group }: { group: ProjectGroup }) {
  const badge = group.server && statusBadge(group.server);
  const Icon = group.server ? IconServer : IconDeviceLaptop;
  return (
    <Group gap={6} px={12} pt={10} pb={4} wrap="nowrap">
      <Icon size={14} stroke={1.6} color="var(--mantine-color-dimmed)" />
      <Text size="xs" fw={600} c="dimmed" truncate>
        {group.name}
      </Text>
      {badge && group.server?.status?.state !== "connected" && (
        <Badge size="xs" variant="light" color={badge.color}>
          {badge.label}
        </Badge>
      )}
    </Group>
  );
}
