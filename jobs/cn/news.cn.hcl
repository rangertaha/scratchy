job "news.cn" {
  title    = "Xinhua (English)"
  lang     = "en"
  enabled  = false
  schedule = "58 19 * * *"
  domains  = ["english.news.cn"]
  start_urls = [
    "https://english.news.cn/china/index.htm",
    "https://english.news.cn/list/china-politics.htm",
    "https://english.news.cn/list/china-business.htm",
    "https://english.news.cn/list/china-society.htm",
    "https://english.news.cn/world/index.htm",
  ]

  rule {
    id            = "articles"
    hosts         = ["english.news.cn"]
    allow         = ["^/\\d{8}/[0-9a-f]{32}/c\\.html$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id    = "sections"
    hosts = ["english.news.cn"]
    allow = [
      "^/(china|world|business|sci-tech|culture|sports|asiapacific)/index\\.htm$",
      "^/list/[A-Za-z-]+\\.htm$",
    ]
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
        value    = ".conTop h1"
        priority = 10
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "#detailContent p"
        priority = 10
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
        value    = ".info .source"
        priority = 10
        transform "replace" {
          pattern = "^\\s*Source:\\s*"
          with    = ""
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..author..name"
        priority = 1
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
        kind     = "css"
        value    = ".info .time"
        priority = 10
        transform "date" {
          format   = "%Y-%m-%d %H:%M:%S"
          timezone = "+08:00"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..datePublished"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..dateModified"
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
