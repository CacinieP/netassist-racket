#lang racket

(require json)

(define pass-item (hasheq 'status "pass" 'details (hasheq)))
(define checks
  (hasheq 'network_connectivity pass-item
          'ip_configuration pass-item
          'dns_resolution (hasheq 'status "fail"
                                      'details (hasheq 'server_source "system"
                                                       'control_latency_ms 8))
          'network_quality pass-item))

(let loop ()
  (define request (read-json))
  (unless (eof-object? request)
    (define id (hash-ref request 'id))
    (define command (hash-ref request 'command))
    (define response
      (case command
        [("snapshot")
         (hasheq 'id id 'ok #t
                 'result (hasheq 'timestamp_ms 123
                                 'hostname "test-host"
                                 'os "macos"
                                 'traffic (hasheq 'rx_bytes 100 'tx_bytes 200)
                                 'connections '()
                                 'interfaces '()
                                 'app_traffic '()))]
        [("capabilities")
         (hasheq 'id id 'ok #t
                 'result (hasheq 'platform "macos"
                                 'supported '("flush_dns_cache" "switch_dns")
                                 'reasons (hasheq)))]
        [("diagnose") (hasheq 'id id 'ok #t 'result (hasheq 'checks checks))]
        [("repair")
         (if (hash-ref request 'allow_system_changes #f)
             (hasheq 'id id 'ok #t 'result (hasheq 'action "flush_dns_cache"
                                                     'executed #t))
             (hasheq 'id id 'ok #f
                     'error (hasheq 'code "confirmation_required"
                                    'message "confirmation required")))]
        [("shutdown") (hasheq 'id id 'ok #t 'result (hasheq 'stopping #t))]
        [else (hasheq 'id id 'ok #f
                      'error (hasheq 'code "unknown_command" 'message "unknown command"))]))
    (write-json response)
    (newline)
    (flush-output)
    (when (equal? command "shutdown") (exit 0))
    (loop)))
