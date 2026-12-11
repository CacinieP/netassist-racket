# NetAssist Racket 命令行协议

## 1. 传输与进程约定

- 编码：UTF-8 JSON；
- 输入：stdin 中一个 JSON 请求；
- 输出：stdout 中一个 JSON 响应；
- 每次进程调用只处理一个请求，不使用 JSON Lines；
- 成功退出码：`0`；
- 请求无效退出码：`2`；
- stdout 不得混入日志、进度文本或 shell 输出；
- `--demo` 使用内置示例请求，不读取真实系统状态。

协议只描述诊断数据，不接收 shell 命令，也不执行请求方提供的任意动作。

## 2. 请求 schema

`version` 当前必须为整数 `1`。`platform` 为 `macos`、`windows`、`linux` 或 `other`。`supported` 是 sidecar/调用方报告的可执行修复动作类型列表。`checks` 当前包含四个检查项，每个检查项包含 `status` 和 `details`。

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `version` | integer | 协议版本，v1 为 `1` |
| `platform` | string | `macos` / `windows` / `linux` / `other` |
| `supported` | string[] | 允许生成建议的 `action_type` 白名单；空数组表示无可执行修复动作 |
| `checks` | object | 诊断快照 |
| `checks.<name>.status` | string | `pass` / `fail` / `warning` |
| `checks.<name>.details` | object | 该检查项的规则相关数据；v1 不在协议层固定其内部键 |

请求示例：

```json
{
  "version": 1,
  "platform": "macos",
  "supported": ["flush_dns_cache"],
  "checks": {
    "network_connectivity": {
      "status": "pass",
      "details": {}
    },
    "ip_configuration": {
      "status": "pass",
      "details": {}
    },
    "dns_resolution": {
      "status": "fail",
      "details": {}
    },
    "network_quality": {
      "status": "warning",
      "details": {}
    }
  }
}
```

## 3. 成功响应 schema

```json
{
  "ok": true,
  "result": {
    "overall_status": "fail",
    "problem_checks": ["dns_resolution", "network_quality"],
    "recommendations": [
      {
        "action_type": "flush_dns_cache",
        "name": "刷新 DNS 缓存",
        "description": "刷新系统 DNS 缓存后重新解析域名。",
        "priority": 1,
        "estimated_time_seconds": 2,
        "risk": "low"
      }
    ],
    "hints": []
  }
}
```

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `ok` | boolean | 成功固定为 `true` |
| `result.overall_status` | string | 聚合状态：任一 `fail` 时为 `fail`；否则任一 `warning` 时为 `warning`；全部 `pass` 时为 `pass` |
| `result.problem_checks` | string[] | 状态为 `fail` 或 `warning` 的检查项名称 |
| `result.recommendations` | object[] | 经过能力过滤后的建议；可以为空 |
| `recommendations[].action_type` | string | 动作类型，必须出现在请求的 `supported` 中 |
| `recommendations[].name` | string | 建议名称 |
| `recommendations[].description` | string | 建议描述 |
| `recommendations[].priority` | number | 规则给出的优先级数值 |
| `recommendations[].estimated_time_seconds` | number | 预计耗时秒数 |
| `recommendations[].risk` | string | 风险标签，例如 `low` |
| `result.hints` | array | 补充提示；内容由规则决定，可以为空 |

建议只是诊断输出，不表示动作已经执行，也不表示当前进程有权限执行该动作。

## 4. 平台与 `supported` 过滤语义

1. `platform` 是诊断上下文，不能单独证明某项修复可用。例如 `platform: "macos"` 不等于自动允许 `flush_dns_cache`。
2. `supported` 是建议生成的权威白名单。规则可以产生候选建议，但只有 `action_type` 存在于 `supported` 中的建议才能进入最终响应。
3. `supported` 为空时，`recommendations` 必须为空数组；问题检查项和提示仍可正常输出。
4. `supported` 只过滤修复建议，不删除检查项，也不把 `fail` 改写成 `pass`。
5. 未来 sidecar 执行修复前必须独立校验平台能力、权限和动作白名单；请求中的 `supported` 不是安全授权。

## 5. 错误策略

请求无法解析或不符合 v1 协议时，返回统一错误对象，并以退出码 `2` 结束：

```json
{
  "ok": false,
  "error": {
    "code": "invalid_request",
    "message": "请求不符合 NetAssist v1 协议"
  }
}
```

典型无效请求包括：

- stdin 不是合法 JSON；
- 根节点不是 JSON 对象；
- `version` 缺失或不是 `1`；
- `platform` 不是允许的枚举值；
- `supported` 不是字符串数组；
- `checks` 缺失、不是对象，或缺少当前四个检查项；
- 检查项不是对象，或 `status` 不是 `pass` / `fail` / `warning`；
- `details` 不是对象。

错误策略是“整次请求失败”，不返回部分诊断结果。错误消息应说明请求问题，但不得回显敏感数据或把输入当作命令执行。第一阶段协议只定义 `invalid_request` 这一公开错误码。

## 6. 性能注意

- 每次进程只处理一个请求，避免为小规模诊断引入常驻服务复杂度；
- 规则输出应保持有界，不复制或无限展开 `details`；
- 建议和提示按固定规则生成，避免依赖遍历顺序或宿主环境；
- 未来若 sidecar 采集变慢，应把采集超时和重试策略放在 sidecar/编排边界，而不是让纯规则函数访问系统。

## 7. 安全注意

- 不接收、不解析、不执行 shell 命令；
- 不把 `details` 中的字符串当作路径、命令行参数、URL 或可执行表达式；
- `action_type` 只是白名单中的标识，不是可动态调用的函数名；
- `supported` 由调用方提供，可能过期或不可信；特权操作必须由 sidecar 再次授权和校验；
- 请求和响应可能包含网络诊断信息，记录日志或展示时应避免泄露密码、令牌和不必要的系统细节；
- 规则内核应保持无系统副作用，特权修复只能通过未来受控的 sidecar 接口进行。
