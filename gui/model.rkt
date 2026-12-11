#lang racket

;; Pure formatting and extraction helpers, shared by smoke tests and the GUI.
(require json racket/list racket/format racket/match
         (file "../lib/diagnostics.rkt"))

(provide field field* text-value scalar->string
         traffic-rates traffic-totals interface-row connection-row
         check-rows connection-matches? diagnosis-view
         sample-history rate-history format-bytes format-rate)

(define missing (string->uninterned-symbol "netassist-missing"))
(define (field* h keys [fallback #f])
  (for/or ([key (in-list keys)])
    (define k (if (hash? h) (hash-ref h key missing) missing))
    (if (not (eq? k missing)) k fallback)))

(define (field h key [fallback #f]) (field* h (list key) fallback))
(define (scalar->string v)
  (cond [(not v) "—"]
        [(string? v) (if (string=? v "") "—" v)]
        [(number? v) (~r v #:precision 2)]
        [(boolean? v) (if v "是" "否")]
        [(list? v) (if (null? v) "—" (string-join (map scalar->string v) ", "))]
        [(hash? v) (format "~a" v)]
        [else (format "~a" v)]))
(define (text-value v) (if (string? v) v (scalar->string v)))

(define (traffic-rates traffic)
  (define down (field* traffic '(rx_bytes_per_sec download_bytes_per_sec download_rate receive_rate rx_rate down_rate down) 0))
  (define up (field* traffic '(tx_bytes_per_sec upload_bytes_per_sec upload_rate transmit_rate tx_rate up_rate up) 0))
  (values (exact->inexact (if (number? down) down 0))
          (exact->inexact (if (number? up) up 0))))

(define (traffic-totals traffic)
  (values (field* traffic '(rx_bytes total_rx_bytes received_bytes bytes_received total_down down_bytes) 0)
          (field* traffic '(tx_bytes total_tx_bytes sent_bytes bytes_sent total_up up_bytes) 0)))

(define (format-bytes n)
  (define x (if (number? n) (exact->inexact n) 0))
  (cond [(>= x 1125899906842624) (format "~a TiB" (~r (/ x 1125899906842624) #:precision 2))]
        [(>= x 1099511627776) (format "~a GiB" (~r (/ x 1099511627776) #:precision 2))]
        [(>= x 1073741824) (format "~a GB" (~r (/ x 1073741824) #:precision 2))]
        [(>= x 1048576) (format "~a MB" (~r (/ x 1048576) #:precision 2))]
        [(>= x 1024) (format "~a KB" (~r (/ x 1024) #:precision 2))]
        [else (format "~a B" (~r x #:precision 0))]))
(define (format-rate bps) (format "~a/s" (format-bytes bps)))

(define (interface-row interface)
  (list (scalar->string (field* interface '(name interface)))
        (string-join (map scalar->string (field* interface '(ipv4 ip ip_address) '())) ", ")
        (string-join (map scalar->string (field* interface '(ipv6) '())) ", ")
        (if (eq? (field interface 'is_up #f) #t) "启用" "停用")))

(define (connection-row connection)
  (list (scalar->string (field* connection '(protocol proto)))
        (format "~a:~a" (scalar->string (field* connection '(local_addr local_address local)))
                (scalar->string (field connection 'local_port)))
        (format "~a:~a" (scalar->string (field* connection '(remote_addr remote_address remote)))
                (scalar->string (field connection 'remote_port)))
        (scalar->string (field* connection '(status state)))
        (scalar->string (field* connection '(pid process_id)))
        (scalar->string (field* connection '(process_name process)))))

(define (connection-matches? row needle protocol)
  (and (or (string=? protocol "全部") (string=? (first row) protocol))
       (or (string=? needle "")
           (for/or ([cell (in-list row)]) (string-contains? cell needle)))))

(define check-labels
  '(("network_connectivity" . "网络连通性")
    ("ip_configuration" . "IP 配置")
    ("dns_resolution" . "DNS 解析")
    ("network_quality" . "网络质量")))
(define (check-rows request)
  (define checks (field request 'checks (hasheq)))
  (for/list ([entry (in-list check-labels)])
    (define c (field* checks (list (car entry) (string->symbol (car entry))) (hasheq)))
    (list (cdr entry)
          (scalar->string (field c 'status "未知"))
          (scalar->string (field* c '(problem message details)))
          (scalar->string (field* c '(advice suggestion details))))))

(define (diagnosis-view request)
  (define h (if (hash? request) request (hasheq)))
  (define checks (field h 'checks (hasheq)))
  (define actions (field h 'supported '()))
  (define result
    (with-handlers ([exn:fail?
                    (lambda (e) (hasheq 'overall_status "unknown" 'recommendations '() 'hints (list (exn-message e))))])
      ;; The pure rules module never executes commands.
      (field (process-request
              (hasheq 'version 1
                      'platform (field h 'platform "other")
                      'supported actions
                      'checks checks))
             'result (hasheq))))
  (values (check-rows h)
          (field result 'overall_status "unknown")
          (field result 'recommendations '())
          (field result 'hints '())
          (field h 'supported '())))

;; history is newest-last and bounded for a single GUI session.
(define (sample-history history rates [limit 180])
  (define pair (cons (+ (current-inexact-milliseconds) 0) rates))
  (define appended (append history (list pair)))
  (if (> (length appended) limit) (drop appended (- (length appended) limit)) appended))
(define (rate-history history which)
  (map (lambda (p) (list (car p) (list-ref p (+ which 1)))) history))
