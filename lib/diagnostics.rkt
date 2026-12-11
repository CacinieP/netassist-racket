#lang racket

;; Pure diagnostic rules ported from CacinieP/NetAssist v0.3.10.
;; This module deliberately performs no I/O and invokes no system commands.

(require json
         racket/list
         racket/match)

(provide (struct-out check)
         (struct-out recommendation)
         check-keys
         make-request
         process-request
         result->jsexpr
         all-supported-actions)

(define check-keys
  '(network_connectivity ip_configuration dns_resolution network_quality))

(struct check (status details) #:transparent)
(struct recommendation
  (type name description priority estimated-time risk)
  #:transparent)

(define statuses '(pass fail warning))
(define platforms '(macos windows linux other))
(define all-supported-actions
  '(flush_dns_cache switch_dns restore_auto_dns release_renew_ip
    toggle_ipv6 reset_adapter reset_network_stack))

(define (symbol-in? value choices)
  (and (symbol? value) (memq value choices)))

(define (invalid message)
  (raise-user-error 'invalid_request message))

(define (check-from-json key value)
  (unless (hash? value)
    (invalid (format "checks.~a must be an object" key)))
  (define raw-status (hash-ref value "status" #f))
  (unless (string? raw-status)
    (invalid (format "checks.~a.status must be a string" key)))
  (define status (string->symbol raw-status))
  (unless (symbol-in? status statuses)
    (invalid (format "checks.~a.status must be pass, fail, or warning" key)))
  (define details (hash-ref value "details" #f))
  (unless (hash? details)
    (invalid (format "checks.~a.details must be an object" key)))
  (check status details))

;; request is (hasheq platform supported checks). Checks use symbol keys.
(define (make-request platform supported checks)
  (hasheq 'platform platform 'supported supported 'checks checks))

(define (parse-request value)
  (unless (hash? value)
    (invalid "request must be a JSON object"))
  (unless (equal? (hash-ref value "version" #f) 1)
    (invalid "version must be 1"))
  (define raw-platform (hash-ref value "platform" #f))
  (unless (string? raw-platform)
    (invalid "platform must be a string"))
  (define platform (string->symbol raw-platform))
  (unless (symbol-in? platform platforms)
    (invalid "platform must be macos, windows, linux, or other"))
  (define raw-supported (hash-ref value "supported" #f))
  (unless (list? raw-supported)
    (invalid "supported must be an array of action names"))
  (unless (andmap string? raw-supported)
    (invalid "supported entries must be strings"))
  (define supported (map string->symbol raw-supported))
  (unless (andmap (lambda (action) (memq action all-supported-actions)) supported)
    (invalid "supported contains an unknown action"))
  (define raw-checks (hash-ref value "checks" #f))
  (unless (hash? raw-checks)
    (invalid "checks must be an object"))
  (define checks
    (for/hasheq ([key (in-list check-keys)])
      (values key (check-from-json key (hash-ref raw-checks (symbol->string key) #f)))))
  (make-request platform supported checks))

(define (overall-status checks)
  (define values (map (lambda (key) (check-status (hash-ref checks key))) check-keys))
  (cond
    [(andmap (lambda (status) (eq? status 'pass)) values) 'pass]
    [(memq 'fail values) 'fail]
    [else 'warning]))

(define (problem-checks checks)
  (for/list ([key (in-list check-keys)]
             #:when (not (eq? (check-status (hash-ref checks key)) 'pass)))
    (symbol->string key)))

(define (reset-stack-description platform)
  (case platform
    [(windows) "重置 Winsock 与 TCP/IP 协议栈（需要管理员权限，通常需要重启电脑，会清空部分网络配置）"]
    [(linux) "重启 NetworkManager 网络服务（需要 root 权限）"]
    [(macos) "重启 mDNSResponder 解析服务并清空 DNS 缓存（需要管理员权限）"]
    [else "重置网络协议栈"]))

;; Catalog is data, so new repairs do not require changing rule control flow.
(define action-catalog
  (hasheq 'flush_dns_cache '("清空DNS缓存" "清空本地DNS解析缓存" 1 2 low)
          'switch_dns '("切换DNS服务器" "把主网络服务的 DNS 改为设置中配置的服务器（持久修改系统配置）" 2 5 medium)
          'restore_auto_dns '("恢复自动DNS" "撤销切换DNS，改回由网络（DHCP）自动下发的 DNS 服务器" 2 5 medium)
          'release_renew_ip '("重新获取IP地址" "释放当前IP并重新向DHCP服务器请求，网络会短暂中断" 1 10 medium)
          'reset_adapter '("重置网络适配器" "禁用并重新启用主网络适配器（需管理员授权）" 2 15 high)
          'reset_network_stack '("重置网络协议栈" #f 3 30 high)
          'toggle_ipv6 '("切换IPv6" "在主网络服务上启用或关闭 IPv6" 3 5 medium)
          'disconnect_abnormal '("断开异常连接" "断开异常的网络连接" 3 5 medium)))

(define (risk-rank risk)
  (case risk [(low) 0] [(medium) 1] [(high) 2]))

(define (make-recommendation type platform)
  (match (hash-ref action-catalog type)
    [(list name description priority seconds risk)
     (recommendation type name
                      (or description (reset-stack-description platform))
                      priority seconds risk)]))

(define (recommendations checks supported platform)
  (define network (hash-ref checks 'network_connectivity))
  (define ip (hash-ref checks 'ip_configuration))
  (define dns (hash-ref checks 'dns_resolution))
  (define quality (hash-ref checks 'network_quality))
  (define gateway-unreachable? (eq? (check-status network) 'fail))
  (define actions '())
  (define hints '())

  ;; DNS: only recommend a resolver switch when a control resolver worked and
  ;; the system resolver was the one tested.
  (unless (eq? (check-status dns) 'pass)
    (set! actions (cons 'flush_dns_cache actions))
    (define details (check-details dns))
    (define control-latency (hash-ref details "control_latency_ms" #f))
    ;; Racket's json reader represents JSON null as the symbol 'null.
    (define control-ok?
      (not (or (false? control-latency) (null? control-latency)
               (eq? control-latency 'null))))
    (define tested-system? (equal? (hash-ref details "server_source" #f) "system"))
    (cond
      [(and control-ok? tested-system?)
       (set! actions (cons 'switch_dns actions))]
      [(and (not control-ok?) (not gateway-unreachable?))
       (set! hints (cons "公共 DNS 也无响应，问题可能不在 DNS 本身，请先排查网络连接" hints))]))

  (unless (eq? (check-status ip) 'pass)
    (set! actions (append '(release_renew_ip reset_adapter) actions)))

  (cond
    [gateway-unreachable?
     (set! hints (append '("检查网线是否插好，或 Wi-Fi 是否已连接到正确的网络"
                          "确认路由器/光猫已通电且指示灯正常，必要时重启路由器"
                          "在系统网络设置中确认网络适配器已启用") hints))
     (set! actions (append '(release_renew_ip reset_network_stack) actions))]
    [(eq? (check-status network) 'warning)
     (set! hints (cons "局域网正常但无法直连公网：可能是运营商或上游线路问题，可尝试重启路由器；通过代理上网时可忽略" hints))])

  (when (eq? (check-status quality) 'fail)
    (set! hints (cons "延迟或丢包偏高：可尝试靠近路由器、改用有线连接或稍后重试" hints)))

  (define ordered
    (for/list ([action (in-list (remove-duplicates actions))]
               #:when (memq action supported))
      (make-recommendation action platform)))
  (define sorted
    (sort ordered
          (lambda (left right)
            (or (< (risk-rank (recommendation-risk left))
                   (risk-rank (recommendation-risk right)))
                (and (= (risk-rank (recommendation-risk left))
                        (risk-rank (recommendation-risk right)))
                     (< (recommendation-priority left)
                        (recommendation-priority right)))))))
  (values (take sorted (min 3 (length sorted))) (reverse hints)))

(define (result->jsexpr checks recommendations hints)
  (hasheq 'overall_status (symbol->string (overall-status checks))
          'problem_checks (problem-checks checks)
          'recommendations
          (for/list ([item (in-list recommendations)])
            (hasheq 'action_type (symbol->string (recommendation-type item))
                    'name (recommendation-name item)
                    'description (recommendation-description item)
                    'priority (recommendation-priority item)
                    'estimated_time_seconds (recommendation-estimated-time item)
                    'risk (symbol->string (recommendation-risk item))))
          'hints hints))

;; Racket's JSON reader uses symbol keys by default. Accept both symbol and
;; string keys so library callers and the JSON CLI share one entry point.
(define (normalize-keys value)
  (cond
    [(hash? value)
     (for/hash ([(key item) (in-hash value)])
       (values (if (symbol? key) (symbol->string key) key)
               (normalize-keys item)))]
    [(list? value) (map normalize-keys value)]
    [else value]))

;; Public entry point used by both the JSON CLI and unit tests.
(define (process-request input)
  (define request (parse-request (normalize-keys input)))
  (define platform (hash-ref request 'platform))
  (define supported (hash-ref request 'supported))
  (define checks (hash-ref request 'checks))
  (define-values (actions hints) (recommendations checks supported platform))
  (hasheq 'ok #t 'result (result->jsexpr checks actions hints)))
