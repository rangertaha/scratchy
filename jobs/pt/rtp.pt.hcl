job "rtp.pt" {
  title       = "RTP Notícias"
  description = "RTP, the Portuguese public broadcaster's news"
  lang        = "pt"
  enabled     = false
  schedule    = "46 9 * * *"
  domains     = ["www.rtp.pt"]
  start_urls  = ["https://www.rtp.pt/noticias/rss", "https://www.rtp.pt/noticias/"]

  rule {
    id            = "feed"
    allow         = ["^/noticias/rss$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/noticias/[a-z0-9-]+/[a-z0-9-]+_[nd]\\d+$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/noticias/$", "^/noticias/[a-z0-9-]+$"]
    deny          = ["^/noticias/(videos|audios|galeria|infografias|imagem-do-dia|rss)$"]
    content_types = ["html"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "article h1"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='twitter:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = "article p.article-lead"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "article .article-body p"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = "article .article-body"
        priority = 1
        transform "replace" {
          pattern = "(?s)\\s*var player\\w+ = new RTPPlayer\\(.*?\"rtpinstanceavailable\".*?\\}\\);\\s*\\}\\);\\s*"
          with    = " "
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "article .autor-meta .info-block"
        priority = 2
        then {
          kind  = "regex"
          value = "^\\s*([^/]+?)\\s*/"
        }
        transform "split" {
          on = ","
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[name='pubdate']@content"
        priority = 2
        transform "date" {
          format   = "%Y-%m-%d %H:%M:%S"
          timezone = "Z"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:pubdate']@content"
        priority = 1
        transform "date" {
          format   = "%Y-%m-%d %H:%M:%S"
          timezone = "Z"
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "article .autor-meta time.ct_mod@datetime"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
