# 界面规范（样式库与组件）

风格依据 IBM Carbon：直角、单一蓝色强调色、细分隔线、4px 间距刻度。基础控件用 Element Plus（主题在 `element.css`），不再自己封装一层。

## 写新界面的顺序

1. **控件**用 Element Plus：按钮、输入框、下拉、开关、弹窗。工具栏里的控件一律 `size="small"`。
2. **结构和文字**用下面的组件和样式类。
3. 还不够时才在组件里写 `<style scoped>`，只写布局（网格、尺寸、滚动），颜色、间距、字号用变量。

## 组件

| 组件 | 用途 |
|---|---|
| `UiField` | 带标签的表单项；`inline` 为标签在左 |
| `UiPanelHeader` | 面板或分区标题，可带数量；默认插槽放右侧操作；`bar` 为带底线的面板顶栏 |
| `UiDialogTitle` | `el-dialog` 的 `#header`：标题 + 副标题；`el-dialog` 同时传 `title`，否则读屏软件读不到弹窗名 |
| `UiFilePicker` | 隐藏的文件框，用任意按钮调用 `open()`，通过 `@pick` 拿文件 |

```vue
<UiPanelHeader bar :title="t('x.title')" :count="items.length">
  <el-button size="small" @click="add">{{ t("x.add") }}</el-button>
</UiPanelHeader>
<UiField :label="t('x.name')">
  <el-input v-model="name" size="small" />
</UiField>
<div v-if="!items.length" class="ui-empty">{{ t("x.empty") }}</div>
```

## 样式类（`patterns.css`）

| 类 | 用途 |
|---|---|
| `ui-muted` / `ui-heading` / `ui-danger-text` | 次要文字 / 小标题 / 警告文字 |
| `ui-mono` | 等宽（SxFy、SML、十六进制） |
| `ui-ellipsis` | 单行截断，**元素要带 `title`** |
| `ui-row`（`is-wrap`）/ `ui-stack` | 横排 / 竖排，间距 8px |
| `ui-well` / `ui-card` | 灰底 / 描边的一组控件 |
| `ui-empty` | 空状态 |
| `ui-code` | SML、报文等预格式文本 |
| `ui-tag`（`is-ok`、`is-warn`） | AR、W 一类标记 |
| `ui-status`、`ui-dot`（`is-ok`、`is-wait`） | 连接状态胶囊 / 圆点 |
| `ui-tabs` | 页签栏，选中项加 `on` |
| `ui-tree` | 套在 `el-tree` 外层，统一配色 |
| `ui-menu` | 右键菜单（`<ul>`，teleport 到 `body`） |

## 变量（`tokens.css`）

- 间距 `--space-1`…`--space-5`：4 / 8 / 12 / 16 / 24
- 字号 `--text-sm` `--text-md` `--text-lg`：12 / 14 / 16
- 字体 `--font-sans` `--font-mono`
- 颜色：`--text` `--muted` `--panel` `--surface-2` `--border` 等，深浅两套

缺颜色时在 `tokens.css` 里加，深浅主题都要给值。

## 检查（`pnpm test`）

- `tests/style.spec.ts`：组件里写死颜色、间距、字号、字体、圆角，或引用了不存在的变量，会失败。
- `tests/layout.spec.ts`：对齐、间距、截断、重叠、漏翻。**新页面或弹窗要在这里加一步打开它。**

文案一律走 `src/i18n/locales/`，中英文两份都要加。
