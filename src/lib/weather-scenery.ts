import { localIdentity, type WeatherCity } from './weather.ts';

// Regional terrain and waterfront architecture are separate from landmarks.
// A county can share the terrain of its prefecture without inheriting its tower.
const terrain = {
  canal: ['江苏', '浙江', '安徽'],
  river: ['江西', '湖北', '湖南', '四川', '福建', '广东', '台湾', '重庆'],
  wall: ['北京', '河北', '山西', '河南', '陕西', '山东'],
  karst: ['广西', '贵州'],
  alpine: ['西藏', '青海', '云南'],
  forest: ['辽宁', '吉林', '黑龙江'],
  grassland: ['内蒙古'],
  desert: ['甘肃', '宁夏', '新疆'],
  palms: ['海南', '澳门'],
  harbor: ['香港', '天津', '上海'],
};
export type Terrain = keyof typeof terrain | 'peaks' | 'coast' | 'delta';
const regions = new Map<string, Terrain>();
for (const [kind, names] of Object.entries(terrain)) {
  for (const name of names) regions.set(name, kind as Terrain);
}

// Coastal counties, mountain corridors and river valleys cross provincial lines.
const districts: Record<Terrain, string[]> = {
  coast: [
    '秦皇岛', '唐山', '沧州', '大连', '丹东', '营口', '盘锦', '葫芦岛', '庄河', '瓦房店', '东港', '兴城',
    '凌海', '烟台', '威海', '青岛', '日照', '潍坊', '东营', '滨州', '黄骅', '龙口', '海阳', '莱州',
    '乳山', '荣成', '胶州', '连云港', '盐城', '南通', '启东', '东台', '舟山', '台州', '温州', '温岭',
    '玉环', '龙港', '福鼎', '宁德', '基隆', '新北', '新竹', '宜兰', '马公', '台东', '厦门', '福州',
    '福清', '泉州', '石狮', '晋江', '漳州',
  ],
  harbor: [
    '宁波', '高雄', '上海', '香港', '深圳', '珠海',
  ],
  palms: [
    '汕头', '汕尾', '陆丰', '惠州', '阳江', '台山', '茂名', '湛江', '雷州', '廉江', '吴川', '北海',
    '防城港', '钦州', '东兴', '景洪', '西双版纳', '德宏', '芒市', '瑞丽', '屏东', '台南', '三亚', '琼海',
    '文昌', '万宁', '东方', '澳门', '海口',
  ],
  delta: [
    '江门', '广州', '东莞', '中山', '佛山', '开平', '恩平', '鹤山', '四会', '揭阳', '普宁', '潮州',
    '台中', '桃园', '彰化',
  ],
  canal: [
    '扬州', '苏州', '杭州', '无锡', '常州', '嘉兴', '湖州', '桐乡', '昆山', '海宁', '聊城', '济宁',
    '临清', '枣庄', '淮安', '泰州', '镇江',
  ],
  river: [
    '锦州', '天津', '长春', '松原', '大庆', '齐齐哈尔', '佳木斯', '包头', '兰州', '银川', '开封', '济南',
    '临沂', '德州', '菏泽', '郑州', '平顶山', '周口', '商丘', '南阳', '漯河', '信阳', '许昌', '驻马店',
    '新乡', '濮阳', '太原', '临汾', '石家庄', '衡水', '廊坊', '保定', '运城', '咸阳', '渭南', '黄石',
    '合肥', '蚌埠', '芜湖', '铜陵', '宜宾', '泸州', '南充', '自贡', '绵阳', '德阳', '眉山', '重庆',
    '成都', '昆明', '曲靖', '玉溪', '台北', '嘉义', '苗栗', '竹北', '南昌', '武汉', '长沙',
  ],
  wall: [
    '西安', '南京', '武威', '徐州', '淮北', '亳州', '襄阳', '荆州', '阆中', '洛阳', '曲阜', '滕州',
    '青州', '登封', '北京',
  ],
  karst: [
    '肇庆', '桂林', '柳州', '贵阳', '安顺', '毕节', '铜仁', '恩施', '利川', '湘西', '吉首', '怀化',
    '永州', '郴州', '崇左', '百色', '河池', '黔南', '张家界', '宜昌', '昭通', '文山', '清远', '英德',
    '南宁',
  ],
  peaks: [
    '花莲', '绍兴', '三门峡', '安康', '汉中', '安庆', '乐山', '南投', '天水', '广元', '韶关', '黄山',
    '池州', '宣城', '六安', '丽水', '金华', '衢州', '泰安', '淄博', '邹城', '十堰', '随州', '衡阳',
    '岳阳', '邵阳', '湘潭', '娄底', '常德', '益阳', '南平', '武夷山', '三明', '龙岩', '赣州', '上饶',
    '鹰潭', '九江', '萍乡', '井冈山', '雅安', '峨眉山', '巴中', '达州', '攀枝花', '西昌', '凉山', '梅州',
    '河源', '云浮', '五指山', '宝鸡', '商洛', '忻州', '长治', '晋城', '阳泉', '吕梁', '焦作', '济源',
    '本溪',
  ],
  grassland: [
    '白城', '通辽', '张家口', '承德', '锡林浩特', '呼伦贝尔', '乌兰浩特', '赤峰', '呼和浩特', '巴彦淖尔', '鄂尔多斯', '乌兰察布',
    '伊宁', '伊犁', '塔城', '博乐', '海北', '海南州', '甘南', '临夏',
  ],
  desert: [
    '中卫', '嘉峪关', '酒泉', '敦煌', '吐鲁番', '哈密', '乌海', '阿拉善盟', '阿拉善左旗', '榆林', '延安', '庆阳',
    '定西', '吴忠', '石嘴山', '海西', '格尔木', '德令哈', '茫崖', '阿里', '噶尔县',
  ],
  forest: [
    '哈尔滨', '沈阳', '吉林', '大兴安岭', '兴安盟', '牙克石', '根河', '阿尔山', '延边', '通化', '白山', '伊春',
    '牡丹江', '黑河', '林芝',
  ],
  alpine: [
    '西宁', '张掖', '陇南', '日喀则', '阿勒泰', '乌鲁木齐', '昌吉', '五家渠', '石河子', '甘孜', '阿坝', '康定',
    '马尔康', '香格里拉', '丽江', '大理', '喀什', '拉萨',
  ],
};
const terrainByCity = new Map<string, Terrain>();
for (const [kind, names] of Object.entries(districts)) {
  for (const name of names) terrainByCity.set(name, kind as Terrain);
}

// These motifs only appear at the corresponding city, never just because of
// the province or a loose name match. Other cities keep their regional scenery.
const landmarks = {
  上海: 'pearl', 北京: 'heaven', 广州: 'canton', 深圳: 'pingan', 天津: 'eye', 重庆: 'hongya',
  杭州: 'westLake', 苏州: 'garden', 南京: 'zifeng', 武汉: 'crane', 西安: 'goose', 成都: 'anshun',
  济南: 'springs', 泰安: 'taishan', 青岛: 'pier', 郑州: 'erqi', 长沙: 'yuelu', 南昌: 'tengwang',
  香港: 'victoria', 澳门: 'macau', 台北: 'taipei', 哈尔滨: 'sophia', 厦门: 'sails', 大连: 'seaBridge',
  拉萨: 'potala', 桂林: 'elephant', 张家界: 'pillars', 黄山: 'pine', 敦煌: 'crescent', 大理: 'threePagodas',
  兰州: 'ironBridge', 嘉峪关: 'pass', 珠海: 'opera', 洛阳: 'gate', 宁波: 'moon', 泉州: 'twinPagodas',
  烟台: 'beacon', 威海: 'frame', 日照: 'lighthouse', 开封: 'ironPagoda', 扬州: 'fivePavilions',
  石家庄: 'steelTower', 太原: 'jinci', 呼和浩特: 'fiveTowers', 沈阳: 'dazheng', 长春: 'jingyue', 合肥: 'qingfeng',
  福州: 'whitePagoda', 南宁: 'tiltedArch', 海口: 'century', 贵阳: 'jiaxiu', 昆明: 'archways', 西宁: 'puning',
  银川: 'haibao', 乌鲁木齐: 'bazaar',
} as const;
export type Landmark = typeof landmarks[keyof typeof landmarks];
export interface CityScenery {
  terrain: Terrain;
  landmark?: Landmark;
  seed: number;
}

export function cityScenery(city?: WeatherCity): CityScenery | undefined {
  if (!city) return;
  const place = localIdentity(city);
  if (!place) return;
  const { name, province, parent } = place;
  const kind = terrainByCity.get(name) ?? terrainByCity.get(parent) ?? regions.get(province);
  if (!kind) return;
  // Stable across languages, dates and resizes. Even adjacent cities have their own silhouette.
  const seed = (Math.round(place.latitude * 10000) * 10000000 + Math.round(place.longitude * 10000)) % 4294967296;
  return { terrain: kind, landmark: landmarks[name as keyof typeof landmarks], seed };
}
