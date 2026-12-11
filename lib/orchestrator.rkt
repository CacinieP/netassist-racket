#lang racket

(require (file "diagnostics.rkt")
         "probe.rkt"
         "sidecar.rkt")

(provide start-orchestrator!
         stop-orchestrator!
         orchestrator-running?
         orchestrator-snapshot
         orchestrator-diagnose
         orchestrator-evaluate
         orchestrator-capabilities
         orchestrator-public-probe
         orchestrator-repair)

(define repair-actions
  '(flush_dns_cache switch_dns restore_auto_dns release_renew_ip
    toggle_ipv6 reset_adapter reset_network_stack))

(define (start-orchestrator! [sidecar-path #f])
  (start-sidecar! sidecar-path))

(define (stop-orchestrator!)
  (stop-sidecar!))

(define (orchestrator-running?)
  (sidecar-running?))

(define (orchestrator-snapshot)
  (sidecar-call "snapshot"))

(define (orchestrator-capabilities)
  (sidecar-call "capabilities"))

(define (orchestrator-diagnose [dns #f])
  (define arguments (if dns (hasheq 'dns dns) (hasheq)))
  (define result (sidecar-call "diagnose" arguments 30000))
  (define capabilities (orchestrator-capabilities))
  (define platform (hash-ref capabilities 'platform "other"))
  (define supported (hash-ref capabilities 'supported '()))
  (hasheq 'version 1
          'platform platform
          'supported supported
          'checks (hash-ref result 'checks (hasheq))))

(define (orchestrator-evaluate [dns #f])
  (define request (orchestrator-diagnose dns))
  (define response (process-request request))
  (hasheq 'request request 'response response))

(define (orchestrator-public-probe [timeout-ms 6000])
  (public-ip-probe timeout-ms))

(define (orchestrator-repair action [arguments (hasheq)])
  (define normalized
    (cond [(symbol? action) action]
          [(string? action) (string->symbol action)]
          [else #f]))
  (unless (and normalized (memq normalized repair-actions))
    (error 'orchestrator-repair "unknown repair action: ~a" action))
  ;; Execution is always explicit. The GUI must confirm before calling this.
  (sidecar-call "repair"
                (hash-set* arguments
                           'action (symbol->string normalized)
                           'allow_system_changes #t)
                30000))
