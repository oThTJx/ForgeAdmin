import { render, screen } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { beforeAll, describe, expect, it } from "vitest";
import i18n from "../../src/i18n";
import { AdminFooter } from "../../src/layout/AdminFooter";

describe("AdminFooter", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });

  it("links the copyright line to the project license", () => {
    render(
      <I18nextProvider i18n={i18n}>
        <AdminFooter />
      </I18nextProvider>,
    );

    const link = screen.getByRole("link", {
      name: i18n.t("layout.copyright", { year: new Date().getFullYear() }),
    });
    expect(link.getAttribute("href")).toBe(
      "https://gitee.com/uking/base-admin/blob/master/LICENSE",
    );
    expect(link.getAttribute("target")).toBe("_blank");
    expect(link.getAttribute("rel")).toContain("noopener");
  });
});
