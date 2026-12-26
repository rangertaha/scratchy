job "lsm.lv" {
  title    = "LSM.lv"
  lang     = "lv"
  enabled  = false
  schedule = "59 11 * * *"
  domains  = ["www.lsm.lv"]
  start_urls = [
    "https://www.lsm.lv/zinas/latvija/",
    "https://www.lsm.lv/zinas/arzemes/",
    "https://www.lsm.lv/zinas/ekonomika/",
  ]

  rule {
    id            = "articles"
    allow         = ["^/raksts/[a-z0-9-]+/[a-z0-9-]+/\\d{2}\\.\\d{2}\\.\\d{4}-[^/?#]+\\.a\\d+/$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/(?:zinas|kultura|sports|dzive-stils)/[a-z0-9-]+/$"]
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
        value    = "h1.article-title"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = ".article-lead"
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
        value    = ".article__body p"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = "article p"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".info-item.authors a"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..author..name"
        priority = 2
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
        kind     = "jsonld"
        value    = "$..datePublished"
        priority = 2
        transform "replace" {
          pattern = "EEST$"
          with    = "+03:00"
        }
        transform "replace" {
          pattern = "EET$"
          with    = "+02:00"
        }
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%:z"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$..dateModified"
        priority = 2
        transform "replace" {
          pattern = "EEST$"
          with    = "+03:00"
        }
        transform "replace" {
          pattern = "EET$"
          with    = "+02:00"
        }
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%:z"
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
