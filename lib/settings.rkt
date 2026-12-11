#lang racket

;; Persistent GUI settings. No subprocesses or network access are performed here.
(require json
         racket/file
         racket/port)

(provide settings-path
         default-settings
         normalize-settings
         settings-load
         settings-save!)

(define default-settings
  (hasheq 'refresh-seconds 2
          'dns "system"
          'auto-diagnose #f))

(define (settings-path)
  (build-path (find-system-path 'config-dir) "netassist" "settings.json"))

(define (valid-refresh? value)
  (and (exact-integer? value) (<= 1 value) (<= value 60)))

(define (normalize-settings value)
  (define h (if (hash? value) value (hasheq)))
  (define get
    (lambda (key fallback)
      (hash-ref h key (hash-ref h (symbol->string key) fallback))))
  (define refresh (get 'refresh-seconds 2))
  (define dns (get 'dns "system"))
  (define auto (get 'auto-diagnose #f))
  (hasheq 'refresh-seconds (if (valid-refresh? refresh) refresh 2)
          'dns (cond [(equal? dns "system") "system"]
                      [(and (string? dns)
                        (regexp-match? #px"^[^\\s/]{1,253}$" dns)
                        (regexp-match? #rx"^[0-9A-Za-z.-]+$" dns))
                   dns]
                   [else "system"])
          'auto-diagnose (eq? auto #t)))

(define (settings-load [path (settings-path)])
  (with-handlers ([exn:fail? (lambda (e)
                               (define backup (format "~a.corrupt" path))
                               (when (and (file-exists? path)
                                          (not (file-exists? backup)))
                                 (with-handlers ([exn:fail? void])
                                   (copy-file path backup #t)))
                               (values default-settings "配置损坏或不可读，已恢复默认值"))])
    (unless (file-exists? path) (values default-settings "使用默认设置"))
    (call-with-input-file path
      (lambda (in)
        (define value (read-json in))
        (unless (hash? value) (error 'settings "配置根节点必须是 JSON 对象"))
        (values (normalize-settings value) "已加载设置")))))

(define (settings-save! settings [path (settings-path)])
  (define normalized (normalize-settings settings))
  (make-directory* (path-only path))
  ;; Same-directory temporary file + atomic replacement, including Windows
  ;; rename handling and cleanup if serialization or replacement fails.
  (call-with-atomic-output-file path
    (lambda (out temporary-path)
      (write-json normalized out)
      (newline out)
      (void temporary-path)))
  normalized)
