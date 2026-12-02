import { dictItemsResource, dictTypesResource } from "@forge/admin-core";
import { useState } from "react";
import { CrudPage } from "../components/crud";
import { Tabs, TabsList, TabsTrigger } from "../components/ui";
import { useAdmin } from "../lib/admin";

export function DictsPage() {
  const { tr } = useAdmin();
  const [tab, setTab] = useState("types");
  return (
    <Tabs value={tab} onValueChange={setTab} className="space-y-4">
      <TabsList>
        <TabsTrigger value="types">{tr("dicts.types")}</TabsTrigger>
        <TabsTrigger value="items">{tr("dicts.items")}</TabsTrigger>
      </TabsList>
      {tab === "types" ? <CrudPage resource={dictTypesResource} /> : <CrudPage resource={dictItemsResource} />}
    </Tabs>
  );
}
