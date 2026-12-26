// 取自原项目 FongMi/TV 网站文档里的 QuickJS 最小点播示例
// (`TV/website/app/spider/page.tsx` 的 `Demo`)，只把媒体地址替换成本地语料站点。
import {Spider} from "catvod";

const BASE = "__BASE__";

const card = (id, name) => ({
  vod_id: id,
  vod_name: name,
  vod_pic: BASE + "/cover.png",
  vod_remarks: "示意",
  vod_year: "2024",
  vod_area: "语料"
});

export default class Demo extends Spider {
  // 回传分类清单。
  homeContent(filter) {
    return {
      class: [{type_id: "movie", type_name: "电影"}]
    };
  }

  // 原示例只有一页；第二页起回传空清单。
  categoryContent(tid, pg, filter, extend) {
    const items = [card("demo-1", "示例项目")];
    return this.page(items, pg, 20);
  }

  // 集数先使用稳定 ID，播放时再取得网址。
  // 原示例是 `demo://episode/1`；本地语料站点用带扩展名的媒体路径，便于播放器识别格式。
  detailContent(ids) {
    const list = ids.map(id => ({
      ...card(id, "示例项目"),
      vod_play_from: "Demo",
      vod_play_url: "第 1 集$demo://clip.mp4"
    }));
    return {list};
  }

  // 将播放 ID 换成实际网址。
  playerContent(flag, id, vipFlags) {
    const url = id.replace("demo://", BASE + "/media/");
    return {parse: 0, url};
  }
}
